use crate::*;

// ============================ SAB 实验：6 真队三轮 ============================
// 结构：9 轮 × 5 槽 = 45 场 = 6 队的 3 个完整单循环（每循环 15 场）。
// YearSchedule 是全局一份、每轮固定 5 个 LeagueMatch 槽，Spring 裁到 9 轮后正好 45 个
// 槽位 —— 和「3 个单循环」严丝合缝。所以日历一格都不用动：把 45 个槽位全部改写成
// 6 真队之间的配对，4 个挂名队就一场不打（0-0），「借挂名比赛」这一招不再需要。
//
// 本版是**实验版**，要验证三件事：
//   ① 同 competition 内改写 team1/team2 会不会卡死（坑#7 是否只发生在跨 competition）；
//   ② 一个队在某轮打 2 场（6 队填 5 槽必然发生）引擎认不认；
//   ③ 0-0 挂名队赛季末会不会被 promotion_series 拉进去。
// 结果：kpl_sab_r6_log.txt（改写结果）、kpl_sab_r6.txt（改写后赛程 + 场次统计）、
//       kpl_sab_groups.txt（积分，含胜负）。
pub(crate) const R6_EXPERIMENT: bool = true;

/// 真 KPL 队名白名单 = roster_for 里有名单的 18 队。
pub(crate) fn is_real_kpl(name: &str) -> bool {
    roster_for(name).is_some()
}

/// 6 队圆桌法单循环：5 轮 × 3 场 = 15 组配对（"list[0] 固定、其余右旋"）。
pub(crate) fn rr_rounds6(teams: &[usize]) -> Vec<Vec<(usize, usize)>> {
    let n = teams.len();
    let mut list = teams.to_vec();
    let mut rounds = Vec::with_capacity(n - 1);
    for _ in 0..n - 1 {
        let mut pairs = Vec::with_capacity(n / 2);
        for i in 0..n / 2 {
            pairs.push((list[i], list[n - 1 - i]));
        }
        rounds.push(pairs);
        let last = list.pop().unwrap();
        list.insert(1, last);
    }
    rounds
}

/// 3 个单循环拍平成 45 组配对。圆桌法里 list[0] 每轮都排在第 1 对，所以拍平后它落在
/// index 0,3,6,...，每 5 槽最多出现 2 次 —— 不会出现一个队一轮打 3 场。
pub(crate) fn three_rr_pairs(teams: &[usize]) -> Vec<(usize, usize)> {
    let rounds = rr_rounds6(teams);
    let mut flat = Vec::new();
    for _ in 0..3 {
        for r in &rounds {
            for &p in r {
                flat.push(p);
            }
        }
    }
    flat
}

/// 联赛里有名单的真 KPL 队（从 standings 的队 id 里按队名白名单挑）。
pub(crate) fn real_teams_in(ctx: &StableServerCtx<'_>, cid: usize) -> Vec<usize> {
    let mut out = Vec::new();
    if let Some(j) = ctx.record_get_json(RecordKindV1::LeagueCompetition, cid, "standings") {
        for r in parse_standings(&j) {
            if seat_is_real(seat_of(ctx, r.team)) {
                out.push(r.team);
            }
        }
    }
    out.sort_unstable();
    out
}

/// Match.team1 / team2 的原始 JSON（per-tick 缓存）。
pub(crate) fn match_side(ctx: &StableServerCtx<'_>, mid: usize, field: &str) -> Option<String> {
    let second = field == "team2";
    if let Some(v) = lock_tick().match_side.get(&(mid, second)).cloned() {
        return v;
    }
    let v = ctx.record_get_json(RecordKindV1::Match, mid, field);
    lock_tick().match_side.insert((mid, second), v.clone());
    v
}

pub(crate) fn match_team(ctx: &StableServerCtx<'_>, mid: usize, field: &str) -> Option<usize> {
    match_side(ctx, mid, field).and_then(|j| parse_ids(&j).first().copied())
}

/// 把 CN S/A/B 三个联赛的 45 场全部改写成「6 真队 × 3 个单循环」。幂等：配对由
/// standings 里的 6 真队决定，重复调用结果相同；前 45 场里已有打完的（旧档）就整联赛跳过。
pub(crate) fn make_sab_r6(ctx: &mut StableServerCtx<'_>) {
    if !R6_EXPERIMENT {
        return;
    }
    // ⚠️ 必须走 `sab_comps`（含赛季兜底），不能再用 `cn_d1_competitions`：
    // 那条链靠 `League.competitions` 反查，实测在夏季会指到上一届，
    // 结果是夏季 45 场维持引擎原样（10 队单循环），真队从没被重排成 3 个单循环。
    let Some(c) = sab_comps(ctx) else { return };
    for cid in [c.s, c.a, c.b] {
        let Some(mj) = ctx.record_get_json(RecordKindV1::LeagueCompetition, cid, "matches") else {
            continue;
        };
        let mids = parse_ids(&mj);
        let real = real_teams_in(ctx, cid);
        if mids.len() < 45 || real.len() != 6 {
            continue;
        }
        if mids[..45].iter().any(|m| is_played(ctx, *m)) {
            continue;
        }
        for (i, &(a, b)) in three_rr_pairs(&real).iter().enumerate() {
            set_match_teams(ctx, mids[i], a, b);
        }
    }
}

// ============================ 每轮积分清零（轮次边界） ============================
// KPL SAB 的语义是「每轮战绩重算」：一轮打完，名次被记录，然后所有队回到 0-0
// 进入下一轮（第三轮的最终名次才是赛季名次）。
// 引擎的 `LeagueCompetition.standings` 是整季累加的（3 个单循环 = 每队 15 场，
// 实测 S组 6 队各 6-9/13-2 这种），所以必须在轮次边界把它清零。
// 边界 = 场上打完的场次数跨过 15 的整数倍（一个 6 队单循环 = 15 场，9 轮 × 5 槽
// 里前 15 场就是第一轮）。清零前先把那张表**快照**下来（= 该轮最终名次，
// 重分组和季后赛要用），快照存在 mod 存档命名空间里，跨读档不丢。
//
// ⚠️ 这同时是一个**安全性实验**：坑#7 记的是「改 standings 会卡死」，但那次是
// 跨 competition 的假说。这里只在同一个 competition 自己的 standings 上写，
// 且只在轮次边界写一次（幂等）。若卡死，把 ROUND_RESET 改成 false 重编即可。
pub(crate) const ROUND_RESET: bool = true;
/// 一个 6 队单循环 = 15 场。
pub(crate) const RR_PER_ROUND: usize = 15;
/// 45 场 / 15 = 3 轮。
pub(crate) const RR_TOTAL_ROUNDS: usize = 3;

/// 该 competition 前 45 场里已打完（running_state 含 "End"）的场次数。
pub(crate) fn rr_played(ctx: &StableServerCtx<'_>, mids: &[usize]) -> usize {
    mids.iter().filter(|m| is_played(ctx, **m)).count()
}

/// standings 按名次排序（真队优先 → 胜场 → set 差 → set 胜 → team id）。
///
/// ⚠️ 「真队优先」这一档不是可选的。CN 每个容器里 10 行有 4 行是 0-0 的挂名队
/// （DSM/YTG/SDG/HZ…），它们一场没打却和打完 5 场的真队同表比较。只按胜场排的话，
/// 一支 0-5 的真队会被 4 支 0-0 挂名队挤到第 10 名，而 `po_plan` 取前 6 名进
/// 季后赛 —— 于是挂名队直接占掉第 6 名以后的席位，混进淘汰赛。
/// （2026-11-01 实测：S 组 #5 Hero 2-3、#6-#9 全是 0-0 挂名、#10 DRG 0-5。）
///
/// 判定用名单白名单（`is_filler_team`），不看战绩：真队哪怕 0-5 也排在挂名队前面。
pub(crate) fn standings_ranked(ctx: &StableServerCtx<'_>, cid: usize) -> Vec<StandRow> {
    let json = ctx
        .record_get_json(RecordKindV1::LeagueCompetition, cid, "standings")
        .unwrap_or_default();
    let mut rows = parse_standings(&json);
    let filler: HashMap<usize, bool> = rows
        .iter()
        .map(|r| (r.team, seat_of(ctx, r.team) == Seat::Filler12))
        .collect();
    rank_rows(&mut rows, &filler);
    rows
}

/// `standings_ranked` 的排序本体，抽成纯函数以便单测（不碰 ctx）。
///
/// 排序键：真队优先 → 胜场 → set 差 → set 胜 → team id。
/// ⚠️ 「真队优先」这一档不是可选的，理由见 `standings_ranked` 的文档注释。
pub(crate) fn rank_rows(rows: &mut [StandRow], filler: &HashMap<usize, bool>) {
    rows.sort_by(|x, y| {
        let fx = filler.get(&x.team).copied().unwrap_or(false);
        let fy = filler.get(&y.team).copied().unwrap_or(false);
        // false(真队) 排前面
        fx.cmp(&fy)
            .then(y.win.cmp(&x.win))
            .then((y.set_win - y.set_lose).cmp(&(x.set_win - x.set_lose)))
            .then(y.set_win.cmp(&x.set_win))
            .then(x.team.cmp(&y.team))
    });
}

/// 把这个 competition 的 standings 全部清零（保留原 key 集合 = 不动参赛队）。
pub(crate) fn zero_standings(ctx: &mut StableServerCtx<'_>, cid: usize) -> bool {
    let json = ctx
        .record_get_json(RecordKindV1::LeagueCompetition, cid, "standings")
        .unwrap_or_default();
    let mut rows = parse_standings(&json);
    if rows.is_empty() {
        return false;
    }
    rows.sort_by_key(|r| r.team);
    let body = rows
        .iter()
        .map(|r| {
            format!(
                "\"{}\":{{\"assist\":0,\"death\":0,\"kill\":0,\"lose\":0,\"set_lose\":0,\"set_win\":0,\"win\":0}}",
                r.team
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    rec_set_json(ctx,
        RecordKindV1::LeagueCompetition,
        cid,
        "standings",
        &format!("{{{}}}", body),
    )
}

/// 轮次边界检查：每打满 15 场进入下一轮 → 快照旧表 + 清零新轮。
/// 幂等：当前轮号记在 mod 存档 `rr_round_{league_type}_{cid}`，重复调用/反复读档
/// 都不会重复清（只在 round 号变大时动作一次）。首次见到（无 key）只记基线、不清，
/// 这样旧档/半截档的累加积分不会被误清。
pub(crate) fn maybe_reset_rounds(ctx: &mut StableServerCtx<'_>) {
    if !ROUND_RESET {
        return;
    }
    // ⚠️ 用 `sab_comps`（含赛季兜底），不是 `cn_d1_competitions`：后者靠
    // `League.competitions` 反查，实测夏季会指到上一届，导致轮次清零整季不跑。
    let Some(sc) = sab_comps(ctx) else { return };
    for cid in [sc.s, sc.a, sc.b] {
        let name = comp_league_name(ctx, cid).unwrap_or_else(|| "?".into());
        if name == "TACJ2" {
            continue; // K甲 是 10 队单循环，没有轮次
        }
        // 重分组后容器里会有「外组队」的 standings 行，真队数会 >6；只要不少于 6
        // 就仍是 R6 版式。旧档 8/3/7 版式（真队 8/3/7）只有 3~8，靠 <6 挡掉 3 队那组。
        if real_teams_in(ctx, cid).len() < 6 {
            continue;
        }
        let Some(mj) = ctx.record_get_json(RecordKindV1::LeagueCompetition, cid, "matches") else {
            continue;
        };
        let mids: Vec<usize> = parse_ids(&mj).into_iter().take(45).collect();
        if mids.len() < 45 {
            continue;
        }
        // 赛季标记 = 本容器第一场比赛 id（每赛季唯一）。用它做 key，避免下赛季
        // 复用同一个 cid 时 rr_round 已是 2、新赛季永远不清零。
        let season_tag = mids[0];
        let round = rr_played(ctx, &mids) / RR_PER_ROUND; // 0=第一轮中, 1=第二轮中...
        let key = format!("rr_round_{}", season_tag);
        let Some(prev_s) = ctx.save_get_string(&key) else {
            ctx.save_set_string(&key, &round.to_string()); // 基线：不清
            continue;
        };
        let prev: usize = prev_s.trim().parse().unwrap_or(round);
        if round <= prev {
            continue;
        }
        // ① 快照刚打完的第 prev+1 轮最终名次（清零前的表就是它）
        let ranked = standings_ranked(ctx, cid);
        let snap = ranked
            .iter()
            .enumerate()
            .map(|(i, r)| format!("{}.{}({}-{})", i + 1, team_name(ctx, r.team), r.win, r.lose))
            .collect::<Vec<_>>()
            .join(" >> ");
        ctx.save_set_string(&format!("rr_snap_{}_{}", season_tag, prev + 1), &snap);
        // ①b 机器可读的本轮名次（只含真正打了这轮的 6 队：15 场 = 每队 5 场）。
        // 重分组要用它 —— 清零之后 standings 就没了，且容器里还有挂名/外组 0-0 行。
        let rank_ids = ranked
            .iter()
            .filter(|r| r.win + r.lose >= 5)
            .map(|r| r.team.to_string())
            .collect::<Vec<_>>()
            .join(",");
        ctx.save_set_string(&format!("rr_rank_{}_{}", season_tag, prev + 1), &rank_ids);
        if prev + 1 == 2 {
            if let Some(st_json) =
                ctx.record_get_json(RecordKindV1::LeagueCompetition, cid, "standings")
            {
                ctx.save_set_string(&format!("rr_standings_{}_2", season_tag), &st_json);
            }
        }
        // ② 第三轮打完 = 常规赛结束：名次要留给赛季末升降级，**不能清零**。
        //    第 1、2 轮边界（15/30 场）才清零进入下一轮；45 场只快照。
        if round >= RR_TOTAL_ROUNDS {
            ctx.save_set_string(&format!("rr_done_{}", season_tag), "1");
            ctx.save_set_string(&key, &round.to_string());
            continue;
        }
        // ③ 清零进入新一轮
        let ok = zero_standings(ctx, cid);
        ctx.save_set_string(
            &format!("rr_zero_{}_{}", season_tag, round),
            if ok { "ok" } else { "FAIL" },
        );
        ctx.save_set_string(&key, &round.to_string());
    }
}

// ============================ 重分组（实验） ============================
// 三轮之间的两次重分组：
//   ① 15 场后（第 1 轮结束）：每组前2→新S、3-4→新A、5-6→新B（纯名次，全量重排）
//   ② 30 场后（第 2 轮结束）：S后2↔A前2、A后2↔B前2（卡位赛，只动 4 队）
// 新组的 15 场写进对应角色容器的下一段槽位（15-29 / 30-44）。
//
// ⚠️ 这是本 mod 第一次把**别的 competition 的队**放进一个容器的 matches 数组。
// 坑#7 的卡死只验证过跨 competition 改 standings；这里只改 Match.team1/team2
// （同容器内改写已验证安全，R6 45/45），standings 交给引擎自己按比赛结果生长。
// 真正要观察的是：引擎给外组队记分时会不会卡死 / 会不会新增 standings 行。
//
// 三组进度不同步（B 组日历比 S/A 晚 4 天），而重分组需要三组同轮名次，所以
// 赛季初会把 A/B 日期对齐到 S、并把第 2/3 段后移 REGROUP_GAP_DAYS 天，
// 保证「三组都过边界 → 有缓冲时间重写下一段 → 下一段才开打」。
pub(crate) const REG_GROUP_EXPERIMENT: bool = true;
pub(crate) const REGROUP_GAP_DAYS: i64 = 5;

/// 第二轮结束用**真打的 BO7 卡位赛**决定第三轮分组（而不是直接按名次搬）。
///   ① 30 场边界先维持第二轮原分组不动（绝不未打先升 A1/A2 或先降 S5/S6），仅用原分组占位第三轮槽位；
///   ② 同时从 2099 孤儿 Match 里借 4 场，改成 BO7（need_win=4）排在 3/12–3/15，
///      追加到 S 容器的 matches 数组尾部（索引 45..48，不影响 45 场正赛），
///      窗口期内持续守护三组归属与积分表不被卡位赛临时胜负污染（并自动自愈 v2.4.0 旧档）；
///   ③ 4 场都 End 后从 Match.running_state.End 里读 winner/比分，
///      若第三轮一场未打就按真实胜负重写 30-44 槽位 + 搬队 + 重写积分表。
pub(crate) const CARD_MATCHES: bool = true;
pub(crate) const CARD_NEED_WIN: i64 = 4;

/// 已打完的轮次 Match 标记 is_practice=true，尝试让联赛/队伍赛程页不再显示
/// 旧组对阵（若引擎不过滤，至少不影响比赛结果）。
pub(crate) const HIDE_PLAYED_PHASES: bool = true;

/// 积分表只保留 6 真队（删掉 4 个挂名队行）。若引擎因缺行出问题，改成 false
/// 并把旧 DLL 换回来即可。
pub(crate) const STRIP_FILLERS: bool = true;

/// 常规赛 45 场打完后，把 4 个挂名队补回积分表（引擎季后赛 8 队签表需要 8 行）。
/// 赛季中（含第三轮）积分表始终只有 6 真队。
pub(crate) const RESTORE_FILLERS_AFTER_REGULAR: bool = true;

/// 重分组时是否把队伍**真正搬进新联赛**（路 B）：
///   - 改 `Team.league_id`（队页面/联赛归属跟着变）
///   - 重写三个容器的 `standings` key 集合（积分表显示新组的 6 真队 + 原 4 挂名）
/// 只改 Match 的「路 A」UI 会一直显示老分组，所以默认关着，等跨 competition
/// 比赛实测通过后再开。开了之后每轮分组会保留到下赛季（make_sab_r6 按 league_id 走）。
pub(crate) const MOVE_TEAMS_EXPERIMENT: bool = true;

pub(crate) fn is_leap_year(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

pub(crate) fn days_in_month(y: i64, m: i64) -> i64 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => if is_leap_year(y) { 29 } else { 28 },
        _ => 30,
    }
}

pub(crate) fn add_days(mut y: i64, mut m: i64, mut d: i64, mut n: i64) -> (i64, i64, i64) {
    while n > 0 {
        d += 1;
        if d > days_in_month(y, m) {
            d = 1;
            m += 1;
            if m > 12 {
                m = 1;
                y += 1;
            }
        }
        n -= 1;
    }
    // 负数必须支持：卡位赛日期 = 第三轮首场 - 4 天。旧实现 while n>0 直接跳过，
    // 导致 -4 天变成当天 → 卡位赛排到第三轮同一天（3/17），只打了 1 场就被放弃。
    while n < 0 {
        d -= 1;
        if d < 1 {
            m -= 1;
            if m < 1 {
                m = 12;
                y -= 1;
            }
            d = days_in_month(y, m);
        }
        n += 1;
    }
    (y, m, d)
}

pub(crate) fn day_ymd(date: &str) -> Option<(i64, i64, i64)> {
    let dp = date.split('T').next()?;
    let mut it = dp.split('-');
    Some((
        it.next()?.parse().ok()?,
        it.next()?.parse().ok()?,
        it.next()?.parse().ok()?,
    ))
}

pub(crate) fn shift_day(date: &str, n: i64) -> String {
    match day_ymd(date) {
        Some((y, m, d)) => {
            let (y2, m2, d2) = add_days(y, m, d, n);
            format!("{:04}-{:02}-{:02}", y2, m2, d2)
        }
        None => date.to_string(),
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct SabComps {
    pub(crate) s: usize,
    pub(crate) a: usize,
    pub(crate) b: usize,
}

/// 当前赛季活跃的 S/A/B 三个 competition id（TACC/TACC2/TACJ）。
///
/// 三级缓存：per-tick `TickCache` → 跨 tick `PlayedCache`（带 id 集守卫）→ 现算。
pub(crate) fn sab_comps(ctx: &StableServerCtx<'_>) -> Option<SabComps> {
    if let Some(v) = lock_tick().sab {
        return v;
    }
    let v = sab_comps_cached(ctx);
    lock_tick().sab = Some(v);
    v
}

/// 跨 tick 版本：用「LeagueCompetition id 集合」当指纹复用上次的解析结果。
///
/// 命中后仍需复核一次——但只复核**选中的三个容器**（3 次 finalized + 3 次 45 场扫描，
/// 全部走 `is_played` 的跨 tick `done` 缓存），而不是全部容器 × 每行 team_league。
pub(crate) fn sab_comps_cached(ctx: &StableServerCtx<'_>) -> Option<SabComps> {
    let ids: Vec<usize> = league_comp_ids(ctx);
    // ⚠️ 必须先把缓存**取出来**再判断，不能让 `lock_played()` 的临时 guard
    // 挂在 `if let` 上活到块尾 —— 块内还要再锁一次，同线程重入必死锁。
    let snap = lock_played().sab_cache.clone();
    if let Some((cached_ids, cached)) = snap {
        if let Some(c) = cached {
            let guard = sab_guard_now(ctx, c);
            if sab_cache_valid(&cached_ids, &ids, &lock_played().sab_guard, &guard) {
                return Some(c);
            }
        } else if cached_ids == ids {
            return None;
        }
    }
    let v = sab_comps_uncached(ctx);
    let guard = v.map(|c| sab_guard_now(ctx, c)).unwrap_or_default();
    {
        let mut p = lock_played();
        p.sab_cache = Some((ids, v));
        p.sab_guard = guard;
    }
    v
}

/// 跨 tick 缓存能否复用。**纯函数**，测试直接打它。
///
/// 两个条件同时满足才复用：
/// 1. `LeagueCompetition` 的 id 集合没变（没有新建/删除容器）；
/// 2. 三个选中容器的 (45 场打完, finalized) 与缓存时一致。
///
/// 第 2 条不能省：容器 id 不变，但 finalized 一变，`sab_comps_live` 的排名规则
/// `(finalized, done)` 就会换答案 —— 赛季末会选错容器。
pub(crate) fn sab_cache_valid(
    cached_ids: &[usize],
    now_ids: &[usize],
    cached_guard: &([bool; 3], [bool; 3]),
    now_guard: &([bool; 3], [bool; 3]),
) -> bool {
    cached_ids == now_ids && cached_guard == now_guard
}

/// 摘出「能改变 `sab_comps_live` 排名」的全部单调量：三个容器的
/// (45 场已打完, finalized)。
pub(crate) fn sab_guard_now(ctx: &StableServerCtx<'_>, c: SabComps) -> ([bool; 3], [bool; 3]) {
    let over = |cid: usize| comp_mids(ctx, cid).map_or(true, |v| season_over(ctx, &v));
    let fin = |cid: usize| is_finalized(ctx, cid);
    (
        [over(c.s), over(c.a), over(c.b)],
        [fin(c.s), fin(c.a), fin(c.b)],
    )
}

pub(crate) fn sab_comps_uncached(ctx: &StableServerCtx<'_>) -> Option<SabComps> {
    let mut t = std::time::Instant::now();
    let (mut s, mut a, mut b) = (None, None, None);
    let d1 = cn_d1_competitions(ctx);
    let d1_ms = t.elapsed().as_millis();
    t = std::time::Instant::now();
    for cid in d1 {
        match comp_league_name(ctx, cid).as_deref() {
            Some("TACC") => s = Some(cid),
            Some("TACC2") => a = Some(cid),
            Some("TACJ") => b = Some(cid),
            _ => {}
        }
    }
    let lnam = t.elapsed().as_millis();
    let found = match (s, a, b) {
        (Some(s), Some(a), Some(b)) => Some(SabComps { s, a, b }),
        _ => None,
    };
    // 快路径：反查出来的三届都还在打（45 场没打完）→ 直接信，不做活体扫描。
    // 绝大多数 tick 走这里，避免每 tick 都扫一遍全部 LeagueCompetition。
    if let Some(f) = found {
        let f_over = comp_mids(ctx, f.s).map_or(true, |v| season_over(ctx, &v));
        if !f_over {
            if PERF_LOG {
                let n = SAB_TICKS.fetch_add(1, Ordering::Relaxed);
                if n < 10 || n % 60 == 0 {
                    po_log_file(&format!("[sab#{n}] fast d1:{d1_ms} name:{lnam}"));
                }
            }
            return Some(f);
        }
    }
    let slow_start = std::time::Instant::now();
    // ⚠️ 兜底：`cn_d1_competitions` 靠 `League.competitions` 反查容器。实测 2026-07-28
    // 的存档里夏季赛 12 个容器已经建好（45 场、日期 7/29 起），但这条反查结果还停在
    // 春季 —— 于是抽签/摘挂名/轮次/重分组/季后赛**全部第一行就 return**，夏季赛
    // 整套 SAB 逻辑一次没跑（存档里没有任何以夏季首场 id 为标记的键，`sab_seed_type`
    // 仍是 Spring）。所以反查结果不能当唯一真相。
    //
    // 判定规则：反查出来的那届如果 45 场已全部打完，就改用「球队归属」活体识别；
    // 活体那届也打完了才回头看谁更新 —— 只信「赛季是否还在进行」，不信反查时效性。
    let live = sab_comps_live(ctx);
    let pick = match (found, live) {
        (None, live) => live,
        (Some(f), None) => Some(f),
        (Some(f), Some(l)) => {
            let l_over = comp_mids(ctx, l.s).map_or(true, |v| season_over(ctx, &v));
            let pick = if !l_over || l.s > f.s { l } else { f };
            Some(pick)
        }
    };
    if PERF_LOG {
        let n = SAB_TICKS.fetch_add(1, Ordering::Relaxed);
        if n < 10 || n % 60 == 0 {
            po_log_file(&format!(
                "[sab#{n}] SLOW d1:{d1_ms} name:{lnam} live:{}",
                slow_start.elapsed().as_millis()
            ));
        }
    }
    pick
}

pub(crate) static SAB_TICKS: AtomicUsize = AtomicUsize::new(0);
pub(crate) static PO_TICKS: AtomicUsize = AtomicUsize::new(0);
pub(crate) static PO_TICKS2: AtomicUsize = AtomicUsize::new(0);

/// 这个容器的前 45 场是否已经全部打完（= 赛季结束）。
pub(crate) fn season_over(ctx: &StableServerCtx<'_>, mids: &[usize]) -> bool {
    let end = mids.len().min(45);
    end > 0 && mids[..end].iter().all(|m| is_played(ctx, *m))
}

/// 按联赛名给 TACC/TACC2/TACJ 各挑一个「当前赛季」容器。
///
/// ⚠️ 不能用 `comp_league_name`（它本身就是 `League.competitions` 反查）——
/// 那条反查正是失效的那一环。这里改用**球队归属**：每个 Team 记录有 `league_id`，
/// 联赛记录有 `name`，所以「容器里多数球队的 league_id 指向哪个联赛」就能确定
/// 它是 S/A/B 里的哪一个。这条链完全不碰 `League.competitions`。
///
/// 优先级：0 = 未 finalize 且 45 场还没打完（正在进行的赛季）
///         1 = 未 finalize 但 45 场已打完（刚打完、还没滚动）
///         2 = 已 finalize
pub(crate) fn sab_comps_live(ctx: &StableServerCtx<'_>) -> Option<SabComps> {
    // 联赛名 → league id（S/A/B/K甲）。
    let mut lid_of: HashMap<&'static str, usize> = HashMap::new();
    for name in ["TACC", "TACC2", "TACJ"] {
        if let Some(lid) = league_id_by_name(ctx, name) {
            lid_of.insert(name, lid);
        }
    }
    if lid_of.len() < 3 {
        return None;
    }
    let mut best: [Option<(usize, u8)>; 3] = [None, None, None]; // (cid, 优先级)
    for cid in ctx.record_ids(RecordKindV1::LeagueCompetition) {
        let Some(mids) = comp_mids(ctx, cid) else { continue };
        if mids.len() < 45 {
            continue; // 不是完整赛程的容器（老档残留 / 空壳）
        }
        // 容器归属：standings 里球队的 league_id 众数。
        let Some(json) = ctx.record_get_json(RecordKindV1::LeagueCompetition, cid, "standings")
        else {
            continue;
        };
        let mut votes: HashMap<&'static str, usize> = HashMap::new();
        let mut total = 0usize;
        for row in parse_standings(&json) {
            let Some(tl) = team_league(ctx, row.team) else { continue };
            total += 1;
            for (name, &lid) in &lid_of {
                if lid == tl {
                    *votes.entry(name).or_insert(0) += 1;
                }
            }
        }
        let Some((name, best_votes)) = votes.into_iter().max_by_key(|(_, n)| *n) else {
            continue;
        };
        // 必须占多数（>50%）：防止 K甲 容器里哪怕混进 1 支刚升上 S/A/B 的席位队
        // 就拿到 1 票并凭更高 cid 劫持掉 S/A/B 主容器。
        if total == 0 || best_votes * 2 <= total {
            continue;
        }
        let idx = match name {
            "TACC" => 0,
            "TACC2" => 1,
            "TACJ" => 2,
            _ => continue,
        };
        let fin = is_finalized(ctx, cid);
        let done = season_over(ctx, &mids);
        let rank: u8 = match (fin, done) {
            (false, false) => 0,
            (false, true) => 1,
            (true, _) => 2,
        };
        let better = match best[idx] {
            None => true,
            Some((old, old_rank)) => rank < old_rank || (rank == old_rank && cid > old),
        };
        if better {
            best[idx] = Some((cid, rank));
        }
    }
    Some(SabComps {
        s: best[0]?.0,
        a: best[1]?.0,
        b: best[2]?.0,
    })
}

/// `LeagueCompetition.finalized`。赛季末本 mod 会强制 finalize A/B。
pub(crate) fn is_finalized(ctx: &StableServerCtx<'_>, cid: usize) -> bool {
    ctx.record_get_json(RecordKindV1::LeagueCompetition, cid, "finalized")
        .map(|s| s.trim() == "true")
        .unwrap_or(false)
}


/// 同上，但不看 finalized。16 场季后赛打完后本 mod 会强制 finalize A/B 容器，
/// 之后 `cn_d1_competitions`（只收未 finalize 的）里就没有 A/B 了，
/// `sab_comps` 随即返回 None。同名的只取 id 最大的（最新一届）。
pub(crate) fn sab_comps_all(ctx: &StableServerCtx<'_>) -> Option<SabComps> {
    if let Some(v) = lock_tick().sab_all {
        return v;
    }
    let v = sab_comps_all_uncached(ctx);
    lock_tick().sab_all = Some(v);
    v
}

pub(crate) fn sab_comps_all_uncached(ctx: &StableServerCtx<'_>) -> Option<SabComps> {
    // 活体识别优先（不碰 `League.competitions` 反查，那条链会停在上一届赛季）。
    // 只有活体识别失败（联赛名/球队归属都对不上）才退回按名字取最大 id。
    if let Some(live) = sab_comps_live(ctx) {
        return Some(live);
    }
    let (mut s, mut a, mut b) = (None, None, None);
    for cid in ctx.record_ids(RecordKindV1::LeagueCompetition) {
        let slot = match comp_league_name(ctx, cid).as_deref() {
            Some("TACC") => &mut s,
            Some("TACC2") => &mut a,
            Some("TACJ") => &mut b,
            _ => continue,
        };
        *slot = Some((*slot).map_or(cid, |old: usize| old.max(cid)));
    }
    Some(SabComps { s: s?, a: a?, b: b? })
}

pub(crate) fn comp_mids(ctx: &StableServerCtx<'_>, cid: usize) -> Option<Vec<usize>> {
    if let Some(v) = lock_tick().comp_mids.get(&cid).cloned() {
        return v;
    }
    let v = ctx
        .record_get_json(RecordKindV1::LeagueCompetition, cid, "matches")
        .map(|mj| parse_ids(&mj));
    lock_tick().comp_mids.insert(cid, v.clone());
    v
}

/// 赛季初（三组一场未打）重排三组日期：
///   - 每个容器每天只打 1 场（原来 5 槽挤在 3 天里，会出现同队一天两赛）
///   - 第 1/2/3 段之间各休 REGROUP_GAP_DAYS 天，给重分组留缓冲 + 给队伍休息
///   - 三个容器用同一天（S 组第 1 场的日期为基准），只是开赛时刻错开
/// 幂等：日期直接从 S 组第 1 场的日期推出来，重复执行结果相同。
pub(crate) fn maybe_normalize_dates(ctx: &mut StableServerCtx<'_>) {
    if !REG_GROUP_EXPERIMENT {
        return;
    }
    let Some(c) = sab_comps(ctx) else { return };
    let mut mids: Vec<Vec<usize>> = Vec::new();
    for cid in [c.s, c.a, c.b] {
        let Some(v) = comp_mids(ctx, cid) else { return };
        if v.len() < 45 {
            return;
        }
        // 只对新赛季（一场未打）做，避免把进行中的日程打乱
        if v[..45].iter().any(|m| is_played(ctx, *m)) {
            return;
        }
        mids.push(v);
    }
    let base_date = match_date(ctx, mids[0][0]);
    if base_date.is_empty() {
        return;
    }
    let base_day = base_date.split('T').next().unwrap_or(&base_date).to_string();

    // 每个容器的开赛时刻（保持原版的黄金档：A 下午、S 傍晚、B 晚上）
    let times = ["17:00:00", "14:00:00", "21:00:00"];
    for (idx, _label) in [(0usize, "S"), (1, "A"), (2, "B")] {
        for i in 0..45 {
            let seg = (i / 15) as i64;
            let offset = i as i64 + seg * REGROUP_GAP_DAYS;
            let want = format!("{}T{}", shift_day(&base_day, offset), times[idx]);
            let mid = mids[idx][i];
            let cur = match_date(ctx, mid);
            if want != cur {
                match_set_date(ctx, mid, &want);
            }
        }
    }
}

/// 读某容器第 n 轮保存下来的「真实参赛 6 队名次」（逗号分隔 team id）。
pub(crate) fn saved_rank(ctx: &StableServerCtx<'_>, cid: usize, round: usize) -> Option<Vec<usize>> {
    let mids = comp_mids(ctx, cid)?;
    let tag = mids.first()?;
    let s = ctx.save_get_string(&format!("rr_rank_{}_{}", tag, round))?;
    let v: Vec<usize> = s
        .split(',')
        .filter_map(|x| x.trim().parse::<usize>().ok())
        .collect();
    (v.len() >= 6).then_some(v)
}

/// 按规则算出新 S/A/B 各 6 队（ranks 的输入顺序 = [S容器, A容器, B容器的名次]）。
pub(crate) fn new_groups(
    round: usize,
    s: &[usize],
    a: &[usize],
    b: &[usize],
) -> Option<([usize; 6], [usize; 6], [usize; 6])> {
    if s.len() < 6 || a.len() < 6 || b.len() < 6 {
        return None;
    }
    Some(if round == 1 {
        // 前三组的前2/中2/后2 → 新 S/A/B
        (
            [s[0], s[1], a[0], a[1], b[0], b[1]],
            [s[2], s[3], a[2], a[3], b[2], b[3]],
            [s[4], s[5], a[4], a[5], b[4], b[5]],
        )
    } else {
        // S后2↔A前2、A后2↔B前2
        (
            [s[0], s[1], s[2], s[3], a[0], a[1]],
            [a[2], a[3], s[4], s[5], b[0], b[1]],
            [b[2], b[3], b[4], b[5], a[4], a[5]],
        )
    })
}

/// 把 6 队单循环的 15 场按顺序写进 mids[start .. start+15]。
pub(crate) fn write_segment(
    ctx: &mut StableServerCtx<'_>,
    mids: &[usize],
    start: usize,
    teams: &[usize; 6],
) -> (usize, usize) {
    let flat: Vec<(usize, usize)> = rr_rounds6(teams).into_iter().flatten().collect();
    let mut ok = 0usize;
    for (k, &(x, y)) in flat.iter().enumerate().take(15) {
        if start + k < mids.len() && set_match_teams(ctx, mids[start + k], x, y) {
            ok += 1;
        }
    }
    (ok, flat.len().min(15))
}

/// 联赛名 → League id（TACC=1 / TACC2=7 / TACJ=5 ...），从 League 记录动态查，
/// 不硬编码，免得 data_setting 改顺序后搬错。首次查询时一次性建完全部 12 联赛索引
/// 并跨 tick 缓存，后续命中 0 FFI。
pub(crate) fn league_id_by_name(ctx: &StableServerCtx<'_>, name: &str) -> Option<usize> {
    if let Some(v) = lock_played().league_by_name.get(name).copied() {
        return v;
    }
    let mut entries: Vec<(String, usize)> = Vec::new();
    let mut found = None;
    for lid in ctx.record_ids(RecordKindV1::League) {
        if let Some(n) = ctx.record_get_string(RecordKindV1::League, lid, "name") {
            if n == name {
                found = Some(lid);
            }
            entries.push((n, lid));
        }
    }
    {
        let mut p = lock_played();
        for (n, lid) in entries {
            p.league_by_name.insert(n, Some(lid));
        }
        if found.is_none() {
            p.league_by_name.insert(name.to_string(), None);
        }
    }
    found
}

// ============================ 每档第一轮抽签 ============================
// 旧做法：分组在 data_setting 生成时就固定（gen_kpl_mod.js shuffle 一次），
// 每一档开赛后再也不会重抽。新做法：每档联赛刚建好、一场未打时，在存档里
// 把 18 支真队随机抽成 3 组 × 6（12 个挂名队 4×3 跟着走），并 push 新闻。
//   - 新档进档（首个 Spring）抽一次；
//   - 夏季赛开赛前（6/22 LeagueScheduleCreate{Summer} + StartRecruit 转会期
//     开始）再抽一次。
// 幂等：按赛季首场比赛 id 存 `draw_done_*`，只在「三容器前 45 场全都没打」时动作。
pub(crate) const DRAW_GROUPS: bool = true;

/// 12 个 CN 挂名队（非 KPL 真队），每组固定 4 个，不参与抽签。
pub(crate) const FILLER_TEAM_NAMES: &[&str] = &[
    "武汉GK", "深圳TCG", "杭州ZQ", "上海DSM",
    "南昌RF", "苏州LSG", "厦门VG", "重庆YTG",
    "成都MT", "南京HZ", "北京SDG", "天津TE",
];

pub(crate) fn is_filler_team(name: &str) -> bool {
    FILLER_TEAM_NAMES.contains(&name)
}

// ============================ 数据包缺失自检 ============================
// 本 mod 的队名是一份**字符串契约**：`roster_for()` 里 18 个真队名、上面 12 个
// 挂名队名，全部由数据包 `kpl_real` 写进存档。只装 kpl_sab 时中国赛区还是原版
// 英文队名（Phantom Worlords…），于是所有认队名的逻辑——抽签、分组、改名、
// 摘挂名、季后赛席位——都会在第一行 `return` 静默跳过，玩家只看到「赛制没生效」，
// 完全看不出原因（2026-11 有玩家反馈过）。
// 所以进档时数一次能认出的真队：少于 18 就推一条新闻，直接告诉他去装数据包。

/// 中国赛区里能认出的真 KPL 席位队数（复用 `Seat` 身份层，与抽签/分组/席位赛同一口径）。
///
/// 兼容队伍改名（通过 `kpl_real` 独有 `t10..t79` 队徽自愈；原版队徽是 `0_1..9_11`，绝不误命中）
/// 以及自建队（在 K甲 或升上临时席位均保持 18 席位完整）。
pub(crate) fn real_pack_team_count(ctx: &StableServerCtx<'_>) -> usize {
    all_real_kpl_team_ids(ctx).len()
}

/// 纯逻辑：根据识别到的 KPL 席位真队数与挂名队数，判断 `kpl_real` 数据包是否在位。
///
/// - 原版未装 `kpl_real`：队名全英文且队徽为 `0_1..9_11`，两项均为 0 ⇒ `false`；
/// - 正常安装 / 改队名 / 自建队（K甲 或升入临时席位）：`real_seats >= 18` ⇒ `true`；
/// - 玩家连名带自定义队徽一起改掉了个别 KPL 队：`real_seats >= 12 && filler_seats >= 8` 仍明确
///   属于已安装 `kpl_real` 的存档，不再误报「数据包缺失」。
pub(crate) fn is_data_pack_present(real_seats: usize, filler_seats: usize) -> bool {
    real_seats >= 18 || (real_seats >= 12 && filler_seats >= 8)
}

pub(crate) fn check_data_pack(ctx: &mut StableServerCtx<'_>) {
    let real_n = real_pack_team_count(ctx);
    let mut by_name = 0usize;
    let mut filler_n = 0usize;
    for tid in ctx.record_ids(RecordKindV1::Team) {
        if is_real_kpl(&team_name(ctx, tid)) {
            by_name += 1;
        }
        if seat_of(ctx, tid) == Seat::Filler12 {
            filler_n += 1;
        }
    }
    let diag = format!(
        "kpl_real 识别：真席位={real_n}（原名={by_name}）/ 挂名={filler_n}（0 = 数据包未装）\n"
    );
    if ctx.save_get_string("kpl_diag_pack").as_deref() != Some(diag.as_str()) {
        ctx.save_set_string("kpl_diag_pack", &diag);
    }
    if is_data_pack_present(real_n, filler_n) {
        // 数据包在位。把提醒标记清掉：玩家以后要是把数据包关了，还会再提醒一次。
        if ctx.save_get_string("pack_missing_warned").is_some() {
            ctx.save_remove_key("pack_missing_warned");
        }
        return;
    }
    // 同一存档只提醒一次（玩家装好数据包后这条自然不再命中）。
    if ctx.save_get_string("pack_missing_warned").is_some() {
        return;
    }
    let content = "未检测到「KPL + Real LoL Teams」数据包（kpl_real）。\n\n\
        当前中国赛区仍是原版英文队名与队徽，本 mod 的抽签、分组、选手改名、摘挂名、\
        席位赛与季后赛修正都不会生效 —— 需要 kpl_real 提供的 KPL 初始队名/队徽体系\
        （装好后可正常兼容自建队与队伍改名）。\n\n\
        请在创意工坊同时启用 kpl_real（3822160023）。\n\
        注意：初始队伍与队徽是在建档时写进存档的，**已有原版存档不会自动补齐，需要开新档**。\n\
        只装 kpl_sab 能改的只有 BO5/BO7 局数，不会有 S/A/B 赛制。\n\n\
        Missing data mod \"KPL + Real LoL Teams\" (kpl_real). The S/A/B format \
        and Seat identity layer rely on the CN team/logo pack it provides \
        (custom expansion teams and team renames are supported once kpl_real is enabled). \
        Enable kpl_real from the Workshop, then start a new career.";
    // 收件人：全部球队。不用 `player_team_id` —— 它的 player 下标语义没有实测过，
    // 推错队玩家就看不到；而这条新闻一个存档最多推一次，推给所有队（含 AI）
    // 的代价可以忽略，还能保证多人存档里每个玩家都收到。
    let mut pushed = false;
    for tid in ctx.record_ids(RecordKindV1::Team) {
        pushed |= ctx.news_push(tid, "KPL 数据包缺失", content, "KPL");
    }
    if pushed {
        ctx.save_set_string("pack_missing_warned", "1");
    }
}

/// 抽签用的小 RNG（xorshift64*）。没有外部 rand 依赖，用系统时间 + 进程 id 播种。
pub(crate) struct DrawRng(pub(crate) u64);

impl DrawRng {
    pub(crate) fn new() -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9E37_79B9_7F4A_7C15);
        Self((nanos ^ ((std::process::id() as u64) << 32) ^ 0x9E37_79B9_7F4A_7C15) | 1)
    }
    pub(crate) fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    pub(crate) fn shuffle<T>(&mut self, v: &mut [T]) {
        for i in (1..v.len()).rev() {
            let j = (self.next() % (i as u64 + 1)) as usize;
            v.swap(i, j);
        }
    }
}

/// 通用单循环赛程生成（Berger 圆桌算法，同时支持偶数队与奇数队）：
/// - 10 队（偶数）：9 轮 × 5 场 = 45 场；
/// - 11 队（奇数，自建队 Expansion 模式 K甲）：补 1 轮空槽位 → 11 轮 × 5 场 = 55 场，
///   每轮 5 场无重队且任意两队恰好交手一次。
pub(crate) fn rr_all_pairs(teams: &[usize]) -> Vec<(usize, usize)> {
    let n = teams.len();
    if n < 2 {
        return Vec::new();
    }
    let mut slots: Vec<Option<usize>> = teams.iter().copied().map(Some).collect();
    if n % 2 != 0 {
        slots.push(None);
    }
    let m = slots.len();
    let mut out = Vec::with_capacity(n * (n - 1) / 2);
    for _ in 0..m - 1 {
        for i in 0..m / 2 {
            if let (Some(a), Some(b)) = (slots[i], slots[m - 1 - i]) {
                out.push((a, b));
            }
        }
        let last = slots.pop().unwrap();
        slots.insert(1, last);
    }
    out
}

/// 改 League.full_name 指向的 i18n key（只动显示名，不动 League.name —— 内部
/// 识别/杯赛种子都靠 name/region_id）。幂等：当前值已匹配时不写，避免无谓清缓存。
pub(crate) fn set_league_display(ctx: &mut StableServerCtx<'_>, league_name: &str, text_key: &str) {
    if let Some(lid) = league_id_by_name(ctx, league_name) {
        let want = format!("#asset/base/text/ui?league.{}", text_key);
        let cur = ctx
            .record_get_string(RecordKindV1::League, lid, "full_name")
            .unwrap_or_default();
        if cur != want {
            let _ = rec_set_string(ctx, RecordKindV1::League, lid, "full_name", &want);
        }
    }
}

/// 第一轮：三个容器显示「一组 / 二组 / 三组」。
pub(crate) fn set_round1_display(ctx: &mut StableServerCtx<'_>) {
    set_league_display(ctx, "TACC", "kplg1");
    set_league_display(ctx, "TACC2", "kplg2");
    set_league_display(ctx, "TACJ", "kplg3");
}

/// 第二轮起：显示「S组 / A组 / B组」。季后赛名由 i18n 的
/// competition_name.league_*_playoff = "KPL 季后赛" 统一提供。
pub(crate) fn set_sab_display(ctx: &mut StableServerCtx<'_>) {
    set_league_display(ctx, "TACC", "tacc");
    set_league_display(ctx, "TACC2", "tacc2");
    set_league_display(ctx, "TACJ", "tacj");
}

/// 季后赛与赛季结算窗口：把 S 容器（TACC）展示名切为 `league.kpl`（`"KPL"`），
/// 让原生冠军新闻、颁奖典礼、最佳阵容与历史荣誉显示「KPL 春/夏季赛」而非「KPL S组」。
pub(crate) fn set_playoff_display(ctx: &mut StableServerCtx<'_>) {
    set_league_display(ctx, "TACC", "kpl");
    set_league_display(ctx, "TACC2", "tacc2");
    set_league_display(ctx, "TACJ", "tacj");
}

/// 纯显示层同步：按当前阶段把三容器的 `League.full_name` 对齐成
/// 「一组/二组/三组」（第一轮，<15 场）、「S组/A组/B组」（第二~三轮）或
/// 「KPL / A组 / B组」（季后赛与赛季结算窗口）。
/// 不改 League.name / 赛区 / 比赛 / 积分，只改 UI 文本引用。
/// 在开服/读档、每档开赛与进季后赛时调用 —— 即使引擎只在读档时解析一次文本，
/// 重进存档后显示的也一定是当前阶段该有的名字。
pub(crate) fn sync_display_names(ctx: &mut StableServerCtx<'_>) {
    let Some(c) = sab_comps(ctx).or_else(|| sab_comps_all(ctx)) else {
        return;
    };
    let mut min_played = usize::MAX;
    let mut sa_done = true;
    for (idx, cid) in [c.s, c.a, c.b].iter().enumerate() {
        let Some(v) = comp_mids(ctx, *cid) else { return };
        let end = v.len().min(45);
        let p = rr_played(ctx, &v[..end]);
        min_played = min_played.min(p);
        if idx < 2 && (end < 45 || p < 45) {
            sa_done = false;
        }
    }
    if sa_done {
        set_playoff_display(ctx);
    } else if min_played >= RR_PER_ROUND {
        set_sab_display(ctx);
    } else {
        set_round1_display(ctx);
    }
}

/// 同步未开打的 K甲（`TACJ2`）容器积分表与赛程（幂等）：
/// - 兼容常规 10 队与自建队 Expansion 11 队（修复旧版 `kgl.len() == 10` 写死导致 11 队完全跳过）；
/// - 严格只收当前属于 K甲（`team_league == Some(kgl_lid)` 且非 S/A/B 席位队、非挂名队）的队伍，
///   彻底消灭已升入 KPL 的队伍残留在 `TACJ2` 容器中导致 5/4 抽签与 `TACC` 重队、瑞士轮坍缩成 15 队的问题。
pub(crate) fn sync_unplayed_kgl_comp(ctx: &mut StableServerCtx<'_>) -> bool {
    let Some(kgl_lid) = league_id_by_name(ctx, "TACJ2") else {
        return false;
    };
    let Some(cid) = unplayed_kgl_comp(ctx, kgl_lid) else {
        return false;
    };
    let mut kgl: Vec<usize> = ctx
        .record_ids(RecordKindV1::Team)
        .into_iter()
        .filter(|&t| {
            let seat = seat_of(ctx, t);
            !seat_is_real(seat)
                && seat != Seat::Filler12
                && team_league(ctx, t) == Some(kgl_lid)
        })
        .collect();
    kgl.sort_unstable();
    kgl.dedup();
    if kgl.len() < 6 {
        return false;
    }
    let kgl_set: HashSet<usize> = kgl.iter().copied().collect();
    let cur_ids: HashSet<usize> = ctx
        .record_get_json(RecordKindV1::LeagueCompetition, cid, "standings")
        .map(|j| parse_standings(&j).into_iter().map(|r| r.team).collect())
        .unwrap_or_default();
    let mids = comp_mids(ctx, cid).unwrap_or_default();
    let matches_clean = !mids.is_empty()
        && mids.iter().all(|&mid| {
            match (match_team(ctx, mid, "team1"), match_team(ctx, mid, "team2")) {
                (Some(a), Some(b)) => kgl_set.contains(&a) && kgl_set.contains(&b) && a != b,
                _ => false,
            }
        });
    if cur_ids == kgl_set && matches_clean {
        return false;
    }
    write_standings_raw(ctx, cid, &kgl);
    let pairs = rr_all_pairs(&kgl);
    if !pairs.is_empty() {
        for (k, &mid) in mids.iter().enumerate() {
            let (a, b) = if k < pairs.len() {
                pairs[k]
            } else {
                let (x, y) = pairs[(k - pairs.len()) % pairs.len()];
                (y, x)
            };
            set_match_teams(ctx, mid, a, b);
        }
    }
    true
}

/// 兜底清理已完赛但含跨区重复队的 K甲（`TACJ2`）积分表（兼容旧版 Expansion 存档升级）：
/// 若某支已升入 KPL（`seat_is_real` 且不属于 K甲）的队仍残留在已完赛的 `TACJ2.standings` 中，
/// 且不在 `TACJ2.playoffs` 比赛里、移除后（或补入缺席的 K甲 真队后）仍有至少 10 支 K甲 队，
/// 则将其从 `TACJ2.standings` 剔除，防止 5/4 抽签时与 `TACC` 产生跨区重队导致东部挑战者杯坍缩成 15 队。
pub(crate) fn sanitize_kgl_standings_overlap(ctx: &mut StableServerCtx<'_>) -> usize {
    let Some(kgl_lid) = league_id_by_name(ctx, "TACJ2") else {
        return 0;
    };
    let Some(kgl_cid) = seat_kgl_comp(ctx) else {
        return 0;
    };
    let Some(mids) = comp_mids(ctx, kgl_cid) else {
        return 0;
    };
    if mids.is_empty() || mids.iter().any(|&m| !is_played(ctx, m)) {
        return 0; // 常规赛未完赛：不可动 standings，否则引擎完赛后会重插
    }
    let Some(raw) = ctx.record_get_json(RecordKindV1::LeagueCompetition, kgl_cid, "standings") else {
        return 0;
    };
    let Some(JVal::Obj(entries)) = jval_parse(&raw) else {
        return 0;
    };
    let mut po_teams: HashSet<usize> = HashSet::new();
    for mid in comp_playoff_ids(ctx, kgl_cid).unwrap_or_default() {
        if let Some(t1) = concrete_team(ctx, mid, "team1") {
            po_teams.insert(t1);
        }
        if let Some(t2) = concrete_team(ctx, mid, "team2") {
            po_teams.insert(t2);
        }
    }
    let mut kept: Vec<(usize, JVal)> = Vec::with_capacity(entries.len());
    let mut removed = 0usize;
    for (k, v) in entries {
        let Ok(tid) = k.parse::<usize>() else {
            continue;
        };
        let is_sab_overlap = seat_is_real(seat_of(ctx, tid))
            && team_league(ctx, tid) != Some(kgl_lid)
            && !po_teams.contains(&tid);
        if is_sab_overlap {
            removed += 1;
            continue;
        }
        kept.push((tid, v));
    }
    if removed == 0 {
        return 0;
    }
    // 尽量补齐缺席的真实 K甲 队至至少 10 队，避免削薄 region 5 队伍池。
    let mut present: HashSet<usize> = kept.iter().map(|(t, _)| *t).collect();
    if kept.len() < 10 {
        let mut extra_kgl: Vec<usize> = ctx
            .record_ids(RecordKindV1::Team)
            .into_iter()
            .filter(|&t| {
                !present.contains(&t)
                    && team_league(ctx, t) == Some(kgl_lid)
                    && !seat_is_real(seat_of(ctx, t))
                    && seat_of(ctx, t) != Seat::Filler12
            })
            .collect();
        extra_kgl.sort_unstable();
        for t in extra_kgl {
            if kept.len() >= 10 {
                break;
            }
            present.insert(t);
            kept.push((
                t,
                JVal::Obj(vec![
                    ("assist".into(), JVal::Int(0)),
                    ("death".into(), JVal::Int(0)),
                    ("kill".into(), JVal::Int(0)),
                    ("lose".into(), JVal::Int(9)),
                    ("set_lose".into(), JVal::Int(27)),
                    ("set_win".into(), JVal::Int(0)),
                    ("win".into(), JVal::Int(0)),
                ]),
            ));
        }
    }
    if kept.len() < 10 {
        return 0;
    }
    kept.sort_by_key(|(t, _)| *t);
    let out = jval_to_string(&JVal::Obj(
        kept.into_iter().map(|(t, v)| (t.to_string(), v)).collect(),
    ));
    if out != raw.trim() {
        rec_set_json(ctx, RecordKindV1::LeagueCompetition, kgl_cid, "standings", &out);
    }
    removed
}

/// 找出最新且一场未打、未 finalize 的 K甲（`TACJ2`）容器，供 `sync_unplayed_kgl_comp` / `maybe_draw_groups` 归位重写。
///
/// 结合 `comp_league_name == "TACJ2"` 与活体 `Team.league_id` 多数投票，避免夏季抽签时
/// `League.competitions` 滞后指向春季容器导致覆盖春季历史积分或漏掉夏季 K甲。
pub(crate) fn unplayed_kgl_comp(ctx: &StableServerCtx<'_>, kgl_lid: usize) -> Option<usize> {
    let mut best: Option<usize> = None;
    for cid in ctx.record_ids(RecordKindV1::LeagueCompetition) {
        if is_finalized(ctx, cid) {
            continue;
        }
        let Some(mids) = comp_mids(ctx, cid) else {
            continue;
        };
        if mids.len() < 45 || mids.iter().any(|&m| match_has_any_set(ctx, m)) {
            continue;
        }
        let by_name = comp_league_name(ctx, cid).as_deref() == Some("TACJ2");
        let by_vote = if by_name {
            true
        } else {
            ctx.record_get_json(RecordKindV1::LeagueCompetition, cid, "standings")
                .map(|json| {
                    let mut votes = 0usize;
                    let mut total = 0usize;
                    for row in parse_standings(&json) {
                        if let Some(tl) = team_league(ctx, row.team) {
                            total += 1;
                            if tl == kgl_lid {
                                votes += 1;
                            }
                        }
                    }
                    total > 0 && votes * 2 > total
                })
                .unwrap_or(false)
        };
        if !by_vote {
            continue;
        }
        best = Some(best.map_or(cid, |old| old.max(cid)));
    }
    best
}

/// 每档联赛刚开始（三容器前 45 场全未打）时抽签：18 真队随机分 3 组 × 6，
/// 12 挂名队 4×3；写 standings / Team.league_id，重排 K甲（防升降级留下的
/// 错位），push 新闻。实际上场的 45 场由后面的 make_sab_r6 按新分组重写。
pub(crate) fn maybe_draw_groups(ctx: &mut StableServerCtx<'_>) {
    if !DRAW_GROUPS {
        return;
    }
    let Some(c) = sab_comps(ctx) else { return };
    let cids = [c.s, c.a, c.b];
    let league_names = ["TACC", "TACC2", "TACJ"];
    let labels = ["一组", "二组", "三组"];
    let mut mids: Vec<Vec<usize>> = Vec::new();
    for &cid in &cids {
        let Some(v) = comp_mids(ctx, cid) else { return };
        if v.len() < 45 {
            return;
        }
        if v[..45].iter().any(|m| is_played(ctx, *m)) {
            return; // 本档已经开打，绝不重抽
        }
        mids.push(v);
    }
    let season_tag = mids[0][0];
    let done_key = format!("draw_done_{}", season_tag);
    if ctx.save_get_string(&done_key).is_some() {
        return;
    }

    let mut reals = all_real_kpl_team_ids(ctx);
    let mut fillers: Vec<usize> = ctx
        .record_ids(RecordKindV1::Team)
        .into_iter()
        .filter(|&t| seat_of(ctx, t) == Seat::Filler12)
        .collect();
    // 少一队就抽不了（分成 3×6 + 3×4 需要这些队）；多出来的队忽略 —— 0.7.0 的
    // Manager career 会在运行期新建/迁入球队，这里不能因为「不是正好 30 支」
    // 就静默放弃整轮抽签，否则挂名队会一直留在积分榜上。
    if reals.len() < 18 || fillers.len() < 12 {
        return;
    }

    let mut rng = DrawRng::new();
    rng.shuffle(&mut reals);
    rng.shuffle(&mut fillers);
    reals.truncate(18);
    fillers.truncate(12);

    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut fgroups: Vec<Vec<usize>> = Vec::new();
    for i in 0..3 {
        groups.push(reals[i * 6..i * 6 + 6].to_vec());
        fgroups.push(fillers[i * 4..i * 4 + 4].to_vec());
    }

    // ① 每个容器 standings = 6 真 + 4 挂，并更新 Team.league_id。
    for i in 0..3 {
        let mut rows = groups[i].clone();
        rows.extend_from_slice(&fgroups[i]);
        write_standings_raw(ctx, cids[i], &rows);
        if let Some(lid) = league_id_by_name(ctx, league_names[i]) {
            let lid = lid.to_string();
            for &t in &rows {
                rec_set_json(ctx, RecordKindV1::Team, t, "league_id", &lid);
            }
        }
    }

    // ② K甲 归位：引擎原生升降级可能把真队降进 K甲、把青训队升进 S/A/B。
    //    只把**既不是 18 真队、也不是 12 挂名、而且在 S/A/B 里**的 CN 队放回 K甲。
    //
    //    ⚠️ 从 K甲 里捞队这一步必须收窄：0.7.0 的 `Expansion` 开档模式会在二级
    //    联赛新建一支空阵容球队，它同样不在这两份名单里。旧写法「非真非挂就归位」
    //    会把玩家自己的新队直接踢进 K甲。
    let cn_lids: Vec<usize> = ["TACC", "TACC2", "TACJ", "TACJ2"]
        .iter()
        .filter_map(|n| league_id_by_name(ctx, n))
        .collect();
    let sab_lids: Vec<usize> = ["TACC", "TACC2", "TACJ"]
        .iter()
        .filter_map(|n| league_id_by_name(ctx, n))
        .collect();
    let kgl_lid = league_id_by_name(ctx, "TACJ2");
    let assigned: HashSet<usize> = reals.iter().chain(fillers.iter()).copied().collect();
    if let Some(kgl_lid) = kgl_lid {
        for t in ctx.record_ids(RecordKindV1::Team) {
            if assigned.contains(&t) {
                continue;
            }
            let lid = ctx
                .record_get_json(RecordKindV1::Team, t, "league_id")
                .and_then(|j| j.trim().parse::<usize>().ok());
            // 只处理「占着 S/A/B 席位但不是本 mod 认得的队」；已经在 K甲 的
            // 队（含玩家的 Expansion 新队、以及原版青训队）保持原样。
            if !lid.map(|l| sab_lids.contains(&l)).unwrap_or(false) {
                continue;
            }
            if !cn_lids.contains(&lid.unwrap_or(0)) {
                continue;
            }
            // 只动「认不出的队」（按 Seat 身份层判：真队/挂名/临时席位/玩家自建队都不动）。
            let seat = seat_of(ctx, t);
            if !seat_is_real(seat) && seat != Seat::Filler12 && seat != Seat::PlayerTeam {
                let _ = rec_set_json(
                    ctx,
                    RecordKindV1::Team,
                    t,
                    "league_id",
                    &kgl_lid.to_string(),
                );
            }
        }
    }

    // ③ K甲 的 standings / 赛程也按归位后的真实 K甲 队重写（同时兼容 10 队与自建队 Expansion 11 队）。
    sync_unplayed_kgl_comp(ctx);

    // ④ 第一轮显示名 + 新闻（全体 18 真队）。
    set_round1_display(ctx);
    let ty = ctx
        .record_get_string(RecordKindV1::LeagueCompetition, c.s, "league_type")
        .unwrap_or_default();
    let split = if ty.to_lowercase().contains("summer") {
        "夏季赛"
    } else {
        "春季赛"
    };
    let title = format!("KPL {}第一轮抽签", split);
    let mut content = format!("KPL {}第一轮抽签结果（每组 6 队，组内单循环）：\n", split);
    for i in 0..3 {
        let names: Vec<String> = groups[i].iter().map(|&t| team_name(ctx, t)).collect();
        content.push_str(&format!("{}：{}\n", labels[i], names.join("、")));
    }
    content.push_str("第一轮结束后按名次重新分为 S组 / A组 / B组。\n");
    for tid in all_real_kpl_team_ids(ctx) {
        ctx.news_push(tid, &title, &content, "KPL");
    }
    ctx.save_set_string(&done_key, "1");
}

/// 取 standings 里某队的**原始成绩对象**（保留 kill/death/assist 等所有字段，
/// 重新写回时不会丢统计）。
pub(crate) fn standings_entry_json(json: &str, tid: usize) -> Option<String> {
    let needle = format!("\"{}\":", tid);
    let pos = json.find(&needle)?;
    let after_key = pos + needle.len();
    let rest = &json[after_key..];
    let brace = rest.find('{')?;
    let start = after_key + brace;
    let b = json.as_bytes();
    let mut depth = 0usize;
    let mut end = start;
    while end < b.len() {
        match b[end] {
            b'{' => depth += 1,
            b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
        end += 1;
    }
    (end < b.len()).then(|| json[start..=end].to_string())
}

/// 按给定的 team id 顺序重写 standings（成绩对象原样保留；新队用 0-0）。
pub(crate) fn write_standings_raw(ctx: &mut StableServerCtx<'_>, cid: usize, ids: &[usize]) -> bool {
    if ids.is_empty() {
        return false;
    }
    let old = ctx
        .record_get_json(RecordKindV1::LeagueCompetition, cid, "standings")
        .unwrap_or_default();
    let zero = "{\"assist\":0,\"death\":0,\"kill\":0,\"lose\":0,\"set_lose\":0,\"set_win\":0,\"win\":0}";
    let body = ids
        .iter()
        .map(|&t| {
            let obj = standings_entry_json(&old, t).unwrap_or_else(|| zero.to_string());
            format!("\"{}\":{}", t, obj)
        })
        .collect::<Vec<_>>()
        .join(",");
    rec_set_json(ctx,
        RecordKindV1::LeagueCompetition,
        cid,
        "standings",
        &format!("{{{}}}", body),
    )
}

/// 容器里现有的挂名队（非 KPL 真队）。
pub(crate) fn filler_teams_in(ctx: &StableServerCtx<'_>, cid: usize) -> Vec<usize> {
    let mut out = Vec::new();
    if let Some(j) = ctx.record_get_json(RecordKindV1::LeagueCompetition, cid, "standings") {
        for r in parse_standings(&j) {
            if !seat_is_real(seat_of(ctx, r.team)) {
                out.push(r.team);
            }
        }
    }
    out.sort_unstable();
    out
}

/// 本容器的 4 个挂名队：优先读赛季初存下的 `rr_fillers_*`；没有就按
/// 「非真队 + Team.league_id == 本容器联赛」动态找。
pub(crate) fn filler_ids_for(
    ctx: &StableServerCtx<'_>,
    cid: usize,
    label: &str,
    tag: usize,
) -> Vec<usize> {
    if let Some(s) = ctx.save_get_string(&format!("rr_fillers_{}_{}", tag, label)) {
        let ids: Vec<usize> = s
            .split(',')
            .filter_map(|x| x.trim().parse().ok())
            .collect();
        if ids.len() >= 4 {
            return ids;
        }
    }
    let from_rows = filler_teams_in(ctx, cid);
    if from_rows.len() >= 4 {
        return from_rows;
    }
    let Some(lid) = comp_league_name(ctx, cid).and_then(|n| league_id_by_name(ctx, &n)) else {
        return Vec::new();
    };
    // 同样走跨 tick 分类表（原先全扫 120 个 Team）。
    let table = league_team_table(ctx);
    table.get(&lid).map(|(_, other)| other.clone()).unwrap_or_default()
}

/// 把 S/A/B 积分表里的挂名队行删掉（只留 6 真队）。幂等；第一次删时把 4 个
/// 挂名队 id 存进 `rr_fillers_*`，赛季末补回季后赛签表用。
pub(crate) fn strip_fillers(ctx: &mut StableServerCtx<'_>, cid: usize, label: &str, tag: usize) -> usize {
    if !STRIP_FILLERS {
        return 0;
    }
    let json = ctx
        .record_get_json(RecordKindV1::LeagueCompetition, cid, "standings")
        .unwrap_or_default();
    let rows = parse_standings(&json);
    if rows.is_empty() {
        return 0;
    }
    let mut real: Vec<usize> = Vec::new();
    let mut fill: Vec<usize> = Vec::new();
    for r in &rows {
        if seat_is_real(seat_of(ctx, r.team)) {
            real.push(r.team);
        } else {
            fill.push(r.team);
        }
    }
    if !fill.is_empty() {
        ctx.save_set_string(
            &format!("rr_fillers_{}_{}", tag, label),
            &fill.iter().map(|t| t.to_string()).collect::<Vec<_>>().join(","),
        );
    }
    if real.len() == 6 && rows.len() > 6 {
        write_standings_raw(ctx, cid, &real);
        return rows.len() - 6;
    }
    0
}

pub(crate) fn strip_fillers_all(ctx: &mut StableServerCtx<'_>) {
    let Some(c) = sab_comps(ctx) else { return };
    let Some(tag) = comp_mids(ctx, c.s).and_then(|v| v.first().copied()) else {
        return;
    };
    for (label, cid) in [("S", c.s), ("A", c.a), ("B", c.b)] {
        strip_fillers(ctx, cid, label, tag);
    }
}

/// 45 场常规赛全部打完后，把 4 个挂名队 0-0 补回积分表。
/// 引擎季后赛是 8 队签表，只有 6 行时可能取不到第 7/8 名。
pub(crate) fn maybe_restore_fillers(ctx: &mut StableServerCtx<'_>) {
    if !RESTORE_FILLERS_AFTER_REGULAR {
        return;
    }
    let mut t = if PERF_LOG {
        Some(std::time::Instant::now())
    } else {
        None
    };
    let mut rb = String::new();
    let c_opt = sab_comps(ctx);
    if let Some(ref mut ts) = t {
        rb.push_str(&format!("sabc:{} ", ts.elapsed().as_millis()));
        *ts = std::time::Instant::now();
    }
    let Some(c) = c_opt else { return };
    let tag_opt = comp_mids(ctx, c.s).and_then(|v| v.first().copied());
    if let Some(ref ts) = t {
        rb.push_str(&format!("mids:{} ", ts.elapsed().as_millis()));
    }
    let Some(tag) = tag_opt else {
        return;
    };
    let mut t_scan = 0u128;
    let mut t_rows = 0u128;
    let mut t_fill = 0u128;
    for (label, cid) in [("S", c.s), ("A", c.a), ("B", c.b)] {
        let s0 = if PERF_LOG { Some(std::time::Instant::now()) } else { None };
        let Some(v) = comp_mids(ctx, cid) else { continue };
        if v.len() < 45 || v[..45].iter().any(|m| !is_played(ctx, *m)) {
            if let Some(ts) = s0 {
                t_scan += ts.elapsed().as_millis();
            }
            continue;
        }
        if let Some(ts) = s0 {
            t_scan += ts.elapsed().as_millis();
        }
        let s1 = if PERF_LOG { Some(std::time::Instant::now()) } else { None };
        let rows = ctx
            .record_get_json(RecordKindV1::LeagueCompetition, cid, "standings")
            .map(|j| parse_standings(&j))
            .unwrap_or_default();
        if rows.len() >= 10 {
            if let Some(ts) = s1 {
                t_rows += ts.elapsed().as_millis();
            }
            continue;
        }
        let s2 = if PERF_LOG { Some(std::time::Instant::now()) } else { None };
        // 引擎 finalize 时可能把积分表压回只剩季后赛球队（S/A 混编的容器甚至只剩
        // 两三行）。国际杯抽签按「每个联赛前 4」凑 16 队种子池，行数不足会让某个
        // 池子凑不满 4 队，抽签的兜底分配就会越界崩溃。所以只要常规赛 45 场打完，
        // 每天都把该联赛的 10 队补齐（原有行和战绩原样保留，缺的队补 0-0）。
        let mut ids: Vec<usize> = standings_ranked(ctx, cid)
            .iter()
            .map(|r| r.team)
            .collect();
        if let Some(lid) = comp_league_name(ctx, cid).and_then(|n| league_id_by_name(ctx, &n)) {
            // 用跨 tick 缓存的分类表（原先每次都全扫 120 个 Team 读队名+league_id，
            // 三个容器就是三遍 —— 实测每帧 149~227ms）。
            let table = league_team_table(ctx);
            if let Some((real, _)) = table.get(&lid) {
                for &t in real {
                    if !ids.contains(&t) {
                        ids.push(t);
                    }
                }
            }
        }
        for f in filler_ids_for(ctx, cid, label, tag) {
            if !ids.contains(&f) {
                ids.push(f);
            }
        }
        if ids.len() > rows.len() {
            ids.truncate(10);
            write_standings_raw(ctx, cid, &ids);
        }
        if let Some(ts) = s2 {
            t_fill += ts.elapsed().as_millis();
        }
    }
    if PERF_LOG {
        let n = RF_TICKS.fetch_add(1, Ordering::Relaxed);
        if n < 10 || n % 60 == 0 {
            po_log_file(&format!(
                "[rf#{n}] {}scan:{t_scan} rows:{t_rows} fill:{t_fill}",
                rb
            ));
        }
    }
}

pub(crate) static RF_TICKS: AtomicUsize = AtomicUsize::new(0);

/// 只认 `{"Normal":id}` 这种已经落地的队伍引用。`CompetitionRank` / `LeagueRank`
/// 里也带数字，但那是容器 id/名次，不是队伍 id，不能混用。
pub(crate) fn concrete_team(ctx: &StableServerCtx<'_>, mid: usize, field: &str) -> Option<usize> {
    let j = match_side(ctx, mid, field)?;
    let p = j.find("\"Normal\"")?;
    parse_ids(&j[p..]).first().copied()
}

// v2.4.0：原 `maybe_fill_b_playoffs` 已彻底移除 —— `TACJ`（B 组）已并入 `region 1`、
// `TACJ2`（K甲）独立守住 `region 5`（`div 0`），引擎国际杯抽签不再读取 `TACJ.playoffs`，
// B 组永久保持 `playoffs = []`，彻底消灭假季后赛与假冠军。

/// 把某容器的 standings key 集合整体换成 teams（全部 0-0）。
/// 注意：这是**换 key 集合**，和每轮清零（保留原 key）不同 —— 引擎的 team→competition
/// 索引如果和 standings key 不一致就可能卡死。所以调用前必须同步改 Team.league_id，
/// 两边一起改才不会脱节。
pub(crate) fn rewrite_standings_keys(ctx: &mut StableServerCtx<'_>, cid: usize, teams: &[usize]) -> bool {
    let mut ids = teams.to_vec();
    ids.sort_unstable();
    ids.dedup();
    if ids.is_empty() {
        return false;
    }
    let body = ids
        .iter()
        .map(|t| {
            format!(
                "\"{}\":{{\"assist\":0,\"death\":0,\"kill\":0,\"lose\":0,\"set_lose\":0,\"set_win\":0,\"win\":0}}",
                t
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    rec_set_json(ctx,
        RecordKindV1::LeagueCompetition,
        cid,
        "standings",
        &format!("{{{}}}", body),
    )
}

/// 路 B：把新组的 6 队真正搬进承办容器。
///   - `Team.league_id` 改成承办容器的 League id
///   - 容器 standings 换成**只有新组 6 真队**（挂名队不再进积分表）
/// 返回 (搬了几队, standings 写入是否成功, 该容器 League id)。
pub(crate) fn move_group_to_container(
    ctx: &mut StableServerCtx<'_>,
    cid: usize,
    league_name: &str,
    teams: &[usize; 6],
) -> (usize, bool, Option<usize>) {
    let lid = league_id_by_name(ctx, league_name);
    let mut moved = 0usize;
    if let Some(lid) = lid {
        for &t in teams {
            if rec_set_json(ctx, RecordKindV1::Team, t, "league_id", &lid.to_string()) {
                moved += 1;
            }
        }
    }
    let ok = if STRIP_FILLERS {
        rewrite_standings_keys(ctx, cid, teams)
    } else {
        let mut rows = teams.to_vec();
        rows.extend(filler_teams_in(ctx, cid));
        rewrite_standings_keys(ctx, cid, &rows)
    };
    (moved, ok, lid)
}

// ============================ 第二轮卡位赛（真打 BO7） ============================

/// 从 Match.running_state 读比赛结果：`{"End":{"winner":12,"team1_score":4,...}}`。
pub(crate) fn match_result(ctx: &StableServerCtx<'_>, mid: usize) -> Option<(usize, i64, i64)> {
    let j = match_running(ctx, mid)?;
    if !j.contains("\"End\"") {
        return None;
    }
    let winner = field_i64(&j, "winner")?;
    if winner < 0 {
        return None;
    }
    Some((
        winner as usize,
        field_i64(&j, "team1_score").unwrap_or(0),
        field_i64(&j, "team2_score").unwrap_or(0),
    ))
}

/// 找 n 个未被任何 competition 引用、日期还在 2099 的等待中 Match。
///
/// ⚠️ **杯赛要读三个字段，不能只读 `matches`。**
/// 2026-11-25 实测发现：`TournamentCompetition` 里真正存场次的是
/// `group_matches`（小组赛，实测 24 场）和 `tournament_matches`（淘汰赛，实测 14 场），
/// 而 `matches` 在三届杯赛里**都是空的**。旧版只读 `matches` ⇒ 杯赛那 114 场
/// 全部被当成「孤儿」，随时可能被借走改成资格赛/卡位赛，把正在进行或已结束的
/// 杯赛打乱（改队名、改日期），而调用方完全看不出异常。
pub(crate) fn find_orphan_matches(ctx: &StableServerCtx<'_>, n: usize) -> Vec<usize> {
    // ⚠️ `n` 是**请求数**，不是池子大小：凑够 n 就 break，所以返回值恒 <= n。
    // 想知道池子到底多大必须用 `count_orphan_matches`（n = usize::MAX）。
    // 2026-11-27 实测踩过这个坑：诊断里写 `find_orphan_matches(ctx, 40)` 再打印
    // 长度，于是「孤儿池可借 40 场」被当成真实池子大小往下推设计 —— 实际存档里
    // 有 468 场孤儿比赛（单循环砍掉的 return-leg）。判断「够不够借」必须用
    // `count_orphan_matches`。
    find_orphan_matches_capped(ctx, n)
}

/// 孤儿池的真实大小：全量扫一遍，不提前 break。
pub(crate) fn count_orphan_matches(ctx: &StableServerCtx<'_>) -> usize {
    find_orphan_matches_capped(ctx, usize::MAX).len()
}

pub(crate) fn find_orphan_matches_capped(ctx: &StableServerCtx<'_>, n: usize) -> Vec<usize> {
    let mut used: HashSet<usize> = HashSet::new();
    for cid in ctx.record_ids(RecordKindV1::LeagueCompetition) {
        if let Some(j) = ctx.record_get_json(RecordKindV1::LeagueCompetition, cid, "matches") {
            used.extend(parse_ids(&j));
        }
        if let Some(j) = ctx.record_get_json(RecordKindV1::LeagueCompetition, cid, "playoffs") {
            used.extend(parse_ids(&j));
        }
    }
    for cid in ctx.record_ids(RecordKindV1::TournamentCompetition) {
        for field in ["matches", "group_matches", "tournament_matches"] {
            if let Some(j) =
                ctx.record_get_json(RecordKindV1::TournamentCompetition, cid, field)
            {
                used.extend(parse_ids(&j));
            }
        }
    }
    let mut out = Vec::new();
    for mid in ctx.record_ids(RecordKindV1::Match) {
        if out.len() >= n {
            break;
        }
        if used.contains(&mid) || is_played(ctx, mid) {
            continue;
        }
        let d = match_date(ctx, mid);
        if d.starts_with("2099") {
            out.push(mid);
        }
    }
    out
}

pub(crate) fn append_matches_to_comp(ctx: &mut StableServerCtx<'_>, cid: usize, extra: &[usize]) -> bool {
    let Some(mj) = ctx.record_get_json(RecordKindV1::LeagueCompetition, cid, "matches") else {
        return false;
    };
    let mut ids = parse_ids(&mj);
    for &m in extra {
        if !ids.contains(&m) {
            ids.push(m);
        }
    }
    let json = format!(
        "[{}]",
        ids.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(",")
    );
    rec_set_json(ctx, RecordKindV1::LeagueCompetition, cid, "matches", &json)
}

/// 把追加的卡位赛 Match 从 competition.matches 里摘掉；**只把未开打的**送回 2099 孤儿区。
///
/// ⚠️ 已打完/已开局的卡位赛必须保留真实比赛日期，绝不能改回 `2099-12-31`：
/// 引擎战队聊天系统（`squad_talk`）收集近 60 天已完成比赛没有 `<= today` 上界，改到 2099 会
/// 永远排在所有真实比赛之后，导致每天无赛过日也反复触发败后对话，且已打完场次本来就不会再借用。
pub(crate) fn remove_card_matches(ctx: &mut StableServerCtx<'_>, cid: usize, extra: &[usize]) {
    if let Some(mj) = ctx.record_get_json(RecordKindV1::LeagueCompetition, cid, "matches") {
        let ids: Vec<usize> = parse_ids(&mj)
            .into_iter()
            .filter(|m| !extra.contains(m))
            .take(45)
            .collect();
        let json = format!(
            "[{}]",
            ids.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(",")
        );
        rec_set_json(ctx, RecordKindV1::LeagueCompetition, cid, "matches", &json);
    }
    for &m in extra {
        park_unplayed_match(ctx, m);
    }
}

/// 把已打完的槽位标成练习赛（尝试让赛程页不再列旧组对阵）。
pub(crate) fn mark_practice_slots(ctx: &mut StableServerCtx<'_>, mids: &[Vec<usize>], end: usize) -> usize {
    let mut n = 0usize;
    if !HIDE_PLAYED_PHASES {
        return 0;
    }
    for v in mids {
        for &mid in v.iter().take(end.min(45)) {
            if match_mark_played_as_practice(ctx, mid) {
                n += 1;
            }
        }
    }
    n
}

/// 某队在一组槽位里的最新比赛日期（取字符串最大，ISO 日期可直接比）。
pub(crate) fn latest_played_day(ctx: &StableServerCtx<'_>, mids: &[Vec<usize>], end: usize) -> Option<String> {
    let mut best: Option<String> = None;
    for v in mids {
        for &mid in v.iter().take(end.min(45)) {
            if !is_played(ctx, mid) {
                continue;
            }
            let d = match_date(ctx, mid);
            if d.is_empty() {
                continue;
            }
            if best.as_ref().map_or(true, |b| d > *b) {
                best = Some(d);
            }
        }
    }
    best.map(|d| d.split('T').next().unwrap_or(&d).to_string())
}

pub(crate) fn match_day(ctx: &StableServerCtx<'_>, mid: usize) -> Option<String> {
    // 语义必须和旧版完全一致：date 字段**存在**就返回 Some（哪怕是个空串），
    // 只有读不到字段才返回 None。`maybe_cards` 靠这个区分「没日期」和「空日期」。
    // 所以这里不能用 `match_date`（它把 None 变成 ""），单独读一次。
    ctx.record_get_string(RecordKindV1::Match, mid, "date")
        .map(|d| d.split('T').next().unwrap_or(&d).to_string())
}

/// 第二轮原分组（S1..S6、A1..A6、B1..B6）：卡位赛尚未全部结束前维持原组不动，
/// 绝不提前把 A1/A2 搬进 S 组或把 B1/B2 搬进 A 组。
pub(crate) fn round2_stay_groups(
    s: &[usize],
    a: &[usize],
    b: &[usize],
) -> Option<[[usize; 6]; 3]> {
    if s.len() < 6 || a.len() < 6 || b.len() < 6 {
        return None;
    }
    Some([
        [s[0], s[1], s[2], s[3], s[4], s[5]],
        [a[0], a[1], a[2], a[3], a[4], a[5]],
        [b[0], b[1], b[2], b[3], b[4], b[5]],
    ])
}

/// 卡位赛窗口期内（已布置但 4 场尚未全部结束、且第三轮一场未打）维持第二轮原分组：
/// - `Team.league_id` 保持 S1..S6 ∈ TACC、A1..A6 ∈ TACC2、B1..B6 ∈ TACJ；
/// - 三容器 `standings` 保持干净的 0-0 原班 6 队（清除引擎因卡位赛挂在 S 容器写入的外组队与临时胜负，
///   同时自动自愈 v2.4.0 遗留档中被提前搬进 S 组的 A1/A2 与搬进 A 组的 B1/B2）；
/// - 未开打的第三轮占位槽位 `mids[30..45]` 保持原组对阵，等 4 场 BO7 全部打完后再由 `apply_card_groups` 覆写为真实分组。
pub(crate) fn keep_round2_groups_during_cards(
    ctx: &mut StableServerCtx<'_>,
    cids: &[usize; 3],
    mids: &[Vec<usize>],
    stay: &[[usize; 6]; 3],
) {
    let league_names = ["TACC", "TACC2", "TACJ"];
    for i in 0..3 {
        let expected_lid = league_id_by_name(ctx, league_names[i]);
        let mut want_ids = stay[i].to_vec();
        want_ids.sort_unstable();

        let cur_rows = ctx
            .record_get_json(RecordKindV1::LeagueCompetition, cids[i], "standings")
            .map(|j| parse_standings(&j))
            .unwrap_or_default();
        let mut cur_ids: Vec<usize> = cur_rows.iter().map(|r| r.team).collect();
        cur_ids.sort_unstable();
        let standings_clean = cur_ids == want_ids
            && cur_rows.iter().all(|r| {
                r.win == 0 && r.lose == 0 && r.set_win == 0 && r.set_lose == 0
            });
        let leagues_clean = expected_lid.map_or(true, |lid| {
            stay[i].iter().all(|&t| team_league(ctx, t) == Some(lid))
        });
        if !standings_clean || !leagues_clean {
            let _ = move_group_to_container(ctx, cids[i], league_names[i], &stay[i]);
        }

        let seg_clean = mids[i].len() >= 45
            && mids[i][30..45].iter().all(|&mid| {
                match (match_team(ctx, mid, "team1"), match_team(ctx, mid, "team2")) {
                    (Some(t1), Some(t2)) => {
                        stay[i].contains(&t1) && stay[i].contains(&t2) && t1 != t2
                    }
                    _ => false,
                }
            });
        if !seg_clean {
            let _ = write_segment(ctx, &mids[i], 2 * RR_PER_ROUND, &stay[i]);
        }
    }
}

/// 按名次写第三轮分组（可重复调用；只在槽位未开打时调用）。
pub(crate) fn apply_card_groups(
    ctx: &mut StableServerCtx<'_>,
    cids: &[usize; 3],
    mids: &[Vec<usize>],
    groups: &[[usize; 6]; 3],
    season_tag: usize,
) -> bool {
    let labels = ["S", "A", "B"];
    let league_names = ["TACC", "TACC2", "TACJ"];
    let mut all_ok = true;
    for i in 0..3 {
        let (ok, total) = write_segment(ctx, &mids[i], 2 * RR_PER_ROUND, &groups[i]);
        let (_moved, st_ok, _lid) =
            move_group_to_container(ctx, cids[i], league_names[i], &groups[i]);
        ctx.save_set_string(
            &format!("rr_group_{}_{}_2", season_tag, labels[i]),
            &groups[i]
                .iter()
                .map(|t| t.to_string())
                .collect::<Vec<_>>()
                .join(","),
        );
        if ok != total || !st_ok {
            all_ok = false;
        }
    }
    ctx.save_set_string(&format!("move_done_{}_2", season_tag), "1");
    all_ok
}

/// 卡位赛结果 → 第三轮分组。
///   S5 vs A2、S6 vs A1：胜者留 S，败者去 A
///   A5 vs B2、A6 vs B1：胜者升 A，败者去 B
pub(crate) fn groups_from_cards(
    s: &[usize],
    a: &[usize],
    b: &[usize],
    pairs: &[(usize, usize)],
    winners: &[usize],
) -> Option<[[usize; 6]; 3]> {
    if s.len() < 6 || a.len() < 6 || b.len() < 6 || pairs.len() != 4 || winners.len() != 4 {
        return None;
    }
    let mut losers = Vec::with_capacity(4);
    for (i, &(x, y)) in pairs.iter().enumerate() {
        losers.push(if winners[i] == x { y } else { x });
    }
    Some([
        [s[0], s[1], s[2], s[3], winners[0], winners[1]],
        [a[2], a[3], losers[0], losers[1], winners[2], winners[3]],
        [b[2], b[3], b[4], b[5], losers[2], losers[3]],
    ])
}

pub(crate) fn notify_cards_scheduled(
    ctx: &mut StableServerCtx<'_>,
    pairs: &[(usize, usize)],
    dates: &[String],
) {
    let mut content = String::from("KPL 第二轮卡位赛（BO7）对阵：\n");
    for (i, &(x, y)) in pairs.iter().enumerate() {
        let d = dates.get(i).cloned().unwrap_or_default();
        let up = if i < 2 { "S/A" } else { "A/B" };
        content.push_str(&format!(
            "{} {} vs {}（{} 卡位）\n",
            d,
            team_name(ctx, x),
            team_name(ctx, y),
            up
        ));
    }
    content.push_str("胜者进入上一组，败者落入下一组。");
    for tid in all_real_kpl_team_ids(ctx) {
        ctx.news_push(tid, "KPL 第二轮卡位赛对阵", &content, "KPL");
    }
}

pub(crate) fn notify_card_results(
    ctx: &mut StableServerCtx<'_>,
    pairs: &[(usize, usize)],
    results: &[(usize, i64, i64)],
    groups: Option<&[[usize; 6]; 3]>,
) {
    if results.is_empty() {
        let content =
            String::from("KPL 第二轮卡位赛未能在第三轮开打前完成，第三轮维持第二轮原分组。\n");
        for tid in all_real_kpl_team_ids(ctx) {
            ctx.news_push(tid, "KPL 卡位赛结果", &content, "KPL");
        }
        return;
    }
    let mut content = String::from("KPL 第二轮卡位赛（BO7）结果：\n");
    for (i, &(x, y)) in pairs.iter().enumerate() {
        let Some(&(winner, s1, s2)) = results.get(i) else {
            continue;
        };
        let (w, l) = if winner == x { (x, y) } else { (y, x) };
        content.push_str(&format!(
            "{} {} - {} {}\n",
            team_name(ctx, x),
            s1,
            s2,
            team_name(ctx, y)
        ));
        content.push_str(&format!(
            "  {} 胜，{} 负\n",
            team_name(ctx, w),
            team_name(ctx, l)
        ));
    }
    if let Some(g) = groups {
        content.push_str("第三轮分组：\n");
        for (label, t) in ["S", "A", "B"].iter().zip(g.iter()) {
            let names: Vec<String> = t.iter().map(|&x| team_name(ctx, x)).collect();
            content.push_str(&format!("{}组：{}\n", label, names.join("、")));
        }
    }
    for tid in all_real_kpl_team_ids(ctx) {
        ctx.news_push(tid, "KPL 卡位赛结果", &content, "KPL");
    }
}

/// 全部真 KPL 队（roster 里的 18 队）——新闻收件人用这个。
/// 旧写法只扫「未 finalize」容器的积分表：16 场季后赛打完后 A/B 被强制
/// finalize，就只剩 S 组，新闻只推给一个联赛（玩家实测反馈「只退给一个联赛里」）。
pub(crate) fn all_real_kpl_team_ids(ctx: &StableServerCtx<'_>) -> Vec<usize> {
    if let Some(v) = lock_tick().real_teams.clone() {
        return v;
    }
    let mut ids: Vec<usize> = ctx
        .record_ids(RecordKindV1::Team)
        .into_iter()
        .filter(|&t| seat_is_real(seat_of(ctx, t)))
        .collect();
    ids.sort_unstable();
    ids.dedup();
    lock_tick().real_teams = Some(ids.clone());
    ids
}

/// 第二轮卡位赛主流程：30 场边界布置 → 4 场 BO7 → 读结果 → 重写第三轮分组。
pub(crate) fn maybe_cards(ctx: &mut StableServerCtx<'_>) {
    if !CARD_MATCHES || !REG_GROUP_EXPERIMENT {
        return;
    }
    let Some(c) = sab_comps(ctx) else { return };
    let cids = [c.s, c.a, c.b];
    let mut mids: Vec<Vec<usize>> = Vec::new();
    let mut played: Vec<usize> = Vec::new();
    for &cid in &cids {
        let Some(v) = comp_mids(ctx, cid) else { return };
        if v.len() < 45 {
            return;
        }
        played.push(v[..45].iter().filter(|m| is_played(ctx, **m)).count());
        mids.push(v);
    }
    let season_tag = mids[0][0];
    let done_key = format!("card_done_{}", season_tag);
    if ctx.save_get_string(&done_key).is_some() {
        return;
    }
    let setup_key = format!("card_setup_{}", season_tag);
    let round3_started = mids
        .iter()
        .any(|v| v[30..45].iter().any(|m| is_played(ctx, *m)));

    if ctx.save_get_string(&setup_key).is_none() {
        // 安全：没有布置记录却有多余 Match 引用（上次写到一半崩溃）→ 先摘掉
        for &cid in &cids {
            if let Some(v) = comp_mids(ctx, cid) {
                if v.len() > 45 {
                    let extra: Vec<usize> = v[45..].to_vec();
                    remove_card_matches(ctx, cid, &extra);
                }
            }
        }
        // 还没到 30 场，或第三轮已经开打（来不及插卡位赛）→ 不动
        if played.iter().any(|&p| p < 2 * RR_PER_ROUND) || round3_started {
            return;
        }
        // 老档可能已经写了第三轮分组；新档由这里写。只要有任一槽位已打就不动。
        let Some(s_rank) = saved_rank(ctx, cids[0], 2) else {
            return;
        };
        let Some(a_rank) = saved_rank(ctx, cids[1], 2) else {
            return;
        };
        let Some(b_rank) = saved_rank(ctx, cids[2], 2) else {
            return;
        };
        let Some(stay) = round2_stay_groups(&s_rank, &a_rank, &b_rank) else {
            return;
        };
        let Some((prov_s, prov_a, prov_b)) = new_groups(2, &s_rank, &a_rank, &b_rank) else {
            return;
        };
        let fallback_provisional = [prov_s, prov_a, prov_b];
        // ① 先检查孤儿 Match 与排期空档（绝不在布置卡位赛前提前把 A1/A2 搬进 S 组）
        let pairs = [
            (s_rank[4], a_rank[1]), // S5 vs A2
            (s_rank[5], a_rank[0]), // S6 vs A1
            (a_rank[4], b_rank[1]), // A5 vs B2
            (a_rank[5], b_rank[0]), // A6 vs B1
        ];
        let card_mids = find_orphan_matches(ctx, 4);
        // 日期：第三轮首场前 4 天开始，但不能早于当前最新已打日期 +1。
        // 三组取最早的那个第三轮首场日，保证三个容器开打前 4 场都结束。
        let r3_day = mids
            .iter()
            .filter_map(|v| {
                match_day(ctx, v[30]).and_then(|d| {
                    d.split('T').next().map(|s| s.to_string())
                })
            })
            .min();
        let r3_first = r3_day.as_ref().map(|d| shift_day(d, -4));
        let last_played = latest_played_day(ctx, &mids, 45);
        let start_day = match (r3_first, last_played) {
            (Some(r3), Some(lp)) => {
                let lp_next = shift_day(&lp, 1);
                if lp_next > r3 {
                    lp_next
                } else {
                    r3
                }
            }
            (Some(r3), None) => r3,
            (None, Some(lp)) => shift_day(&lp, 1),
            (None, None) => String::from("2026-03-12"),
        };
        let mut dates: Vec<String> = Vec::new();
        for k in 0..4 {
            dates.push(shift_day(&start_day, k as i64));
        }
        // 安全阀：缺孤儿槽位或 4 场排不下第三轮首场前时，才跳过卡位赛并回退到直接按名次升降。
        let no_room = r3_day
            .as_ref()
            .map(|r3| dates.last().map_or(true, |d| d.as_str() >= r3.as_str()))
            .unwrap_or(false);
        if card_mids.len() != 4 || no_room {
            apply_card_groups(ctx, &cids, &mids, &fallback_provisional, season_tag);
            mark_practice_slots(ctx, &mids, 2 * RR_PER_ROUND);
            ctx.save_set_string(&done_key, "1");
            ctx.save_set_string(&format!("regroup_done_{}_2", season_tag), "1");
            return;
        }
        // ② 正常排入 4 场 BO7 卡位赛：打完前维持第二轮原分组（S5/S6 留 S、A1/A2 留 A、B1/B2 留 B）
        keep_round2_groups_during_cards(ctx, &cids, &mids, &stay);
        // ③ 旧的两轮标练习赛（赛程页尽量不再显示旧组对阵）
        mark_practice_slots(ctx, &mids, 2 * RR_PER_ROUND);
        for (i, &mid) in card_mids.iter().enumerate() {
            let (x, y) = pairs[i];
            let date = format!("{}T19:00:00", dates[i]);
            match_activate_custom(ctx, mid, x, y, CARD_NEED_WIN, &date);
        }
        append_matches_to_comp(ctx, cids[0], &card_mids);
        ctx.save_set_string(
            &format!("card_mids_{}", season_tag),
            &card_mids
                .iter()
                .map(|m| m.to_string())
                .collect::<Vec<_>>()
                .join(","),
        );
        ctx.save_set_string(
            &format!("card_pairs_{}", season_tag),
            &pairs
                .iter()
                .map(|(x, y)| format!("{},{}", x, y))
                .collect::<Vec<_>>()
                .join(";"),
        );
        ctx.save_set_string(&setup_key, "1");
        notify_cards_scheduled(ctx, &pairs, &dates);
        return;
    }

    // ---- 已布置，检查结果 ----
    let card_mids: Vec<usize> = ctx
        .save_get_string(&format!("card_mids_{}", season_tag))
        .unwrap_or_default()
        .split(',')
        .filter_map(|x| x.trim().parse().ok())
        .collect();
    let pair_ids: Vec<usize> = ctx
        .save_get_string(&format!("card_pairs_{}", season_tag))
        .unwrap_or_default()
        .split(';')
        .flat_map(|p| p.split(',').filter_map(|x| x.trim().parse::<usize>().ok()))
        .collect();
    if card_mids.len() != 4 || pair_ids.len() != 8 {
        ctx.save_set_string(&done_key, "1");
        return;
    }
    let pairs: Vec<(usize, usize)> = pair_ids.chunks(2).map(|c| (c[0], c[1])).collect();
    let results: Vec<Option<(usize, i64, i64)>> =
        card_mids.iter().map(|&m| match_result(ctx, m)).collect();
    let all_end = results.iter().all(Option::is_some);

    if all_end {
        let res: Vec<(usize, i64, i64)> = results.into_iter().flatten().collect();
        let winners: Vec<usize> = res.iter().map(|r| r.0).collect();
        let Some(s_rank) = saved_rank(ctx, cids[0], 2) else {
            return;
        };
        let Some(a_rank) = saved_rank(ctx, cids[1], 2) else {
            return;
        };
        let Some(b_rank) = saved_rank(ctx, cids[2], 2) else {
            return;
        };
        let final_groups = groups_from_cards(&s_rank, &a_rank, &b_rank, &pairs, &winners);
        let can_rewrite = !round3_started
            && mids
                .iter()
                .all(|v| v[30..45].iter().all(|m| !is_played(ctx, *m)));
        if can_rewrite {
            if let Some(g) = &final_groups {
                apply_card_groups(ctx, &cids, &mids, g, season_tag);
            }
        }
        notify_card_results(ctx, &pairs, &res, if can_rewrite { final_groups.as_ref() } else { None });
        remove_card_matches(ctx, cids[0], &card_mids);
        ctx.save_set_string(&done_key, "1");
        ctx.save_set_string(&format!("regroup_done_{}_2", season_tag), "1");
        return;
    }

    if round3_started {
        // 4 场没打完第三轮就开了：放弃卡位赛，保留临时分组
        remove_card_matches(ctx, cids[0], &card_mids);
        notify_card_results(ctx, &pairs, &[], None);
        ctx.save_set_string(&done_key, "1");
        ctx.save_set_string(&format!("regroup_done_{}_2", season_tag), "1");
        return;
    }

    // 仍在卡位赛窗口内：对尚未开局的卡位赛兜底锁死 BO7，并自愈旧版 set_bo 读档时误改回 BO5 的存档。
    let want_card_nw = CARD_NEED_WIN.to_string();
    for &mid in &card_mids {
        set_need_win(ctx, mid, &want_card_nw);
    }
    // 同步守护窗口期分组归属与积分表：清除引擎因卡位赛挂在 S 容器写入的外组临时胜负，
    // 并自动自愈 v2.4.0 旧档中在卡位赛前已被提前搬进 S 组的 A1/A2（及搬进 A 组的 B1/B2）。
    if let (Some(s_rank), Some(a_rank), Some(b_rank)) = (
        saved_rank(ctx, cids[0], 2),
        saved_rank(ctx, cids[1], 2),
        saved_rank(ctx, cids[2], 2),
    ) {
        if let Some(stay) = round2_stay_groups(&s_rank, &a_rank, &b_rank) {
            keep_round2_groups_during_cards(ctx, &cids, &mids, &stay);
        }
    }
}

/// 边界检查 + 执行重分组。只有三组都跨过边界才动作；每轮只做一次
/// （key 用「S 容器首场 id + 轮号」，每赛季唯一）。
pub(crate) fn maybe_regroup(ctx: &mut StableServerCtx<'_>) {
    if !REG_GROUP_EXPERIMENT {
        return;
    }
    let Some(c) = sab_comps(ctx) else { return };
    let cids = [c.s, c.a, c.b];
    let labels = ["S", "A", "B"];
    let mut mids: Vec<Vec<usize>> = Vec::new();
    let mut played: Vec<usize> = Vec::new();
    for &cid in &cids {
        let Some(v) = comp_mids(ctx, cid) else { return };
        if v.len() < 45 {
            return;
        }
        played.push(rr_played(ctx, &v[..45]));
        mids.push(v);
    }
    let season_tag = mids[0][0];

    for (round, boundary) in [(1usize, RR_PER_ROUND), (2usize, 2 * RR_PER_ROUND)] {
        // 第二轮的第三轮分组由卡位赛流程（maybe_cards）负责：先写临时分组，
        // 4 场 BO7 打完后再改成最终分组。这里不要直接按名次定死。
        if round == 2 && CARD_MATCHES {
            continue;
        }
        let done_key = format!("regroup_done_{}_{}", season_tag, round);
        if ctx.save_get_string(&done_key).is_some() {
            continue;
        }
        if played.iter().any(|&p| p < boundary) {
            continue;
        }
        // 名次快照必须三组都在（每组的 15 场边界触发 maybe_reset_rounds 时写入）
        let Some(s_rank) = saved_rank(ctx, cids[0], round) else {
            continue;
        };
        let Some(a_rank) = saved_rank(ctx, cids[1], round) else {
            continue;
        };
        let Some(b_rank) = saved_rank(ctx, cids[2], round) else {
            continue;
        };
        let Some((ns, na, nb)) = new_groups(round, &s_rank, &a_rank, &b_rank) else {
            continue;
        };
        let start = boundary;
        let blocked = mids
            .iter()
            .any(|m| m[start..start + 15].iter().any(|x| is_played(ctx, *x)));
        if blocked {
            continue;
        }
        let groups = [&ns, &na, &nb];
        let league_names = ["TACC", "TACC2", "TACJ"];
        for i in 0..3 {
            write_segment(ctx, &mids[i], start, groups[i]);
            // 路 B（实验）：把队伍真正搬进新联赛，并换掉 standings 的 key 集合，
            // 让 UI 的积分表/队伍归属跟实际分组一致。
            if MOVE_TEAMS_EXPERIMENT {
                move_group_to_container(ctx, cids[i], league_names[i], groups[i]);
            }
            // 记录本容器这一轮的 6 队（下一轮名次用）
            ctx.save_set_string(
                &format!("rr_group_{}_{}_{}", season_tag, labels[i], round),
                &groups[i].iter().map(|t| t.to_string()).collect::<Vec<_>>().join(","),
            );
        }
        // 第一轮打完：把 0-14 槽位标成练习赛，尽量让赛程页不再列旧组对阵
        if round == 1 {
            mark_practice_slots(ctx, &mids, RR_PER_ROUND);
            // 第一轮结束 → 显示名从「一组/二组/三组」切回「S组/A组/B组」。
            set_sab_display(ctx);
        }
        // 每轮新分组 push 成新闻（跟赛季初抽签一样，所有 CN 队伍都收到）
        notify_regroup(ctx, round, &groups);
        if MOVE_TEAMS_EXPERIMENT {
            ctx.save_set_string(&format!("move_done_{}_{}", season_tag, round), "1");
        }
        ctx.save_set_string(&done_key, "1");
    }
}

/// 路 B 的补搬：老档里重分组已经只改了 Match（路 A），没有搬队。
/// 读每轮存下来的 `rr_group_*`，如果该轮下一段还没开打，就把队伍补搬过去
/// （league_id + standings key 集合）。新档在 `maybe_regroup` 里已经搬过、
/// 会写 `move_done_*` 标记，这里直接跳过。
pub(crate) fn maybe_repair_moves(ctx: &mut StableServerCtx<'_>) {
    if !MOVE_TEAMS_EXPERIMENT {
        return;
    }
    let Some(c) = sab_comps(ctx) else { return };
    let cids = [c.s, c.a, c.b];
    let labels = ["S", "A", "B"];
    let league_names = ["TACC", "TACC2", "TACJ"];
    let Some(mids0) = comp_mids(ctx, cids[0]) else { return };
    let Some(&season_tag) = mids0.first() else { return };
    for round in 1usize..=2 {
        let done_key = format!("move_done_{}_{}", season_tag, round);
        if ctx.save_get_string(&done_key).is_some() {
            continue;
        }
        // 该轮对应的下一段（round*15 .. round*15+15）必须一场未打，否则补搬会
        // 把已打出来的积分表一起重置，损失战绩。
        let start = round * RR_PER_ROUND;
        let mut safe = true;
        for &cid in &cids {
            let Some(v) = comp_mids(ctx, cid) else {
                safe = false;
                break;
            };
            if v.len() < start + 15 || v[start..start + 15].iter().any(|m| is_played(ctx, *m)) {
                safe = false;
                break;
            }
        }
        if !safe {
            continue;
        }
        let mut parsed: Vec<[usize; 6]> = Vec::new();
        for label in labels {
            let key = format!("rr_group_{}_{}_{}", season_tag, label, round);
            let Some(s) = ctx.save_get_string(&key) else {
                parsed.clear();
                break;
            };
            let ids: Vec<usize> = s
                .split(',')
                .filter_map(|x| x.trim().parse().ok())
                .collect();
            if ids.len() != 6 {
                parsed.clear();
                break;
            }
            parsed.push([ids[0], ids[1], ids[2], ids[3], ids[4], ids[5]]);
        }
        if parsed.len() != 3 {
            continue;
        }
        for i in 0..3 {
            move_group_to_container(ctx, cids[i], league_names[i], &parsed[i]);
        }
        let refs = [&parsed[0], &parsed[1], &parsed[2]];
        notify_regroup(ctx, round, &refs);
        ctx.save_set_string(&done_key, "1");
    }
}

/// 重分组结果 push 成新闻（每轮一次）。标题写清是**下一轮**的分组，
/// 这样旧新闻不会被误当成当前分组。推给所有 CN 真队。
pub(crate) fn notify_regroup(
    ctx: &mut StableServerCtx<'_>,
    round: usize,
    groups: &[&[usize; 6]; 3],
) {
    let next = round + 1;
    let stage = match next {
        2 => "第二",
        3 => "第三",
        _ => "下一",
    };
    let title = format!("KPL 第{}轮分组", stage);
    let mut content = format!("KPL 第{}轮结束，第{}轮分组如下：\n", round, stage);
    for (label, g) in ["S", "A", "B"].iter().zip(groups.iter()) {
        let names: Vec<String> = g.iter().map(|&t| team_name(ctx, t)).collect();
        content.push_str(&format!("{}组：{}\n", label, names.join("、")));
    }
    for tid in all_real_kpl_team_ids(ctx) {
        ctx.news_push(tid, &title, &content, "KPL");
    }
}

/// 每赛季轮换时：记上赛季名次 + dump 当前分组（按 league_type 每季一次）。
pub(crate) fn maybe_sab_seed(ctx: &mut StableServerCtx<'_>) {
    let Some(c) = sab_comps(ctx) else { return };
    let ty = [c.s, c.a, c.b]
        .iter()
        .find_map(|&cid| ctx.record_get_string(RecordKindV1::LeagueCompetition, cid, "league_type"))
        .unwrap_or_else(|| String::from("?"));
    if ctx.save_get_string("sab_seed_type").as_deref() == Some(ty.as_str()) {
        return;
    }
    // 第一轮分组的新闻改由 maybe_draw_groups 用「一组/二组/三组」推送。
    ctx.save_set_string("sab_seed_type", &ty);
}

