use crate::*;

// ======================== 杯赛席位替换（挂名队 / 重复队 -> 真队） ========================
//
// 背景：国际杯参赛队按「联赛最终名次」取——Masters 取各赛区 1-4，Challengers
// 东/西区取 5-10。CN 赛区第 7-10 名是 0-0 的挂名队（TCG/ZQ/DSM…），于是它们
// 会被抽进东区；另外名次编码之前 RW 在 S/A 两张表里都有名次，会同时出现在
// Masters 和东区。
//
// 改名额分配（少发 CN 席位）实测走不通：东区是 12 队 4 组 × 3，少 2 队就变成
// 4 组 × 2，抽签兜底分配越界崩溃（tournament.rs len 2 index 2）。
// 所以保留席位，**抽签之后**只改杯赛记录里的队伍：
//   - 挂名队 / 已经出现在前面杯赛里的真队 -> 没进任何杯赛的真 KPL 队
//     （候选顺序 = 官方最终名次，其次 team id）
//   - 只动 TournamentCompetition 的 team_seeds/groups/statistics 和组内比赛的
//     team1/team2；不碰积分表、名次、升降级。
//   - 幂等；任何一场小组/淘汰赛已 End（或杯赛已 finalize）就整届跳过。
pub(crate) const SWAP_CUP_FILLERS: bool = true;

/// 官方最终 1-10 名（统一季后赛 5 场排位赛的结果，和「KPL 最终名次」新闻同源）。
/// 季后赛没打完/存档里没有槽位 id 时返回空。
///
/// ⚠️ 用 `sab_comps` 选中的 S 容器算。赛季滚动后它可能还指着**上一季**的容器
/// （实测 2026-12-03 的存档：2027 春季已打完，`sab_comps` 仍选中首场=98 的
/// 2026 春季容器）。要「某一届大师赛该用哪一季的名次」时用
/// `final_rank_teams_before`，那个按日期挑赛季。
pub(crate) fn final_rank_teams(ctx: &StableServerCtx<'_>) -> Vec<usize> {
    let Some(c) = sab_comps(ctx).or_else(|| sab_comps_all(ctx)) else {
        return Vec::new();
    };
    let Some(s_mids) = comp_mids(ctx, c.s) else {
        return Vec::new();
    };
    final_rank_for_s_mids(ctx, &s_mids)
}

/// 从 S 容器的 45 场 id 列表算官方 1-10 名（复用 `final_ranking`，同时兼容 15 场新制与历史 16 场旧档）。
pub(crate) fn final_rank_for_s_mids(ctx: &StableServerCtx<'_>, s_mids: &[usize]) -> Vec<usize> {
    if s_mids.len() < 45 {
        return Vec::new();
    }
    let tag = s_mids[0];
    let (Some(s_po), Some(a_po)) = (
        save_id_list(ctx, &format!("po_sids_{}", tag)),
        save_id_list(ctx, &format!("po_aids_{}", tag)),
    ) else {
        return Vec::new();
    };
    if s_po.len() < 8 || a_po.len() < 8 {
        return Vec::new();
    }
    let mut po_mids: Vec<usize> = Vec::with_capacity(16);
    for k in 0..8 {
        po_mids.push(s_po[k]);
        po_mids.push(a_po[k]);
    }
    final_ranking(ctx, &po_mids).unwrap_or_default()
}

/// 某一届大师赛容器开赛前**最近打完**的那届统一季后赛名次。
///
/// `deadline` = 大师赛容器首场比赛日（`YYYY-MM-DD`）。在所有 S 容器里挑
/// 「季后赛末日晚于等于赛季起点、且不晚于 deadline」的那个，取它的最终名次。
/// 找不到（例如所有容器都比它晚）就返回空 —— **绝不退回去用别的赛季的名次**，
/// 那会把去年冠军写进今年大师赛。
///
/// 返回值带上选中那届的季后赛末日，调用方把它写进诊断键：万一挑错了赛季，
/// 从存档里能一眼看出用的是哪一届（否则只看队 id 完全看不出来）。
///
/// ⚠️ 只取「季后赛末日在 deadline 前 **60 天内**」的那届：大师赛 5 月开打，
/// 归属它的季后赛 4 月底结束，间隔仅一周左右。若引擎提前建好了**下一届**
/// 大师赛容器（比如现在 2027-05，容器已是 2028-05），只按「不晚于 deadline」
/// 取最近一届就会取到 2027 那届 —— 于是把今年冠军塞进明年赛事。60 天窗口
/// 天然把它们分开，同时给改期留足余量。
pub(crate) const MASTERS_RANK_WINDOW_DAYS: i64 = 60;

/// 纯判定：`last`（某届季后赛末日）是否可能是 `deadline`（大师赛首场日）的
/// 名次来源。必须同时满足「不晚于开赛日」与「在开赛日前 N 天内」。
pub(crate) fn rank_source_usable(last: &str, deadline: &str) -> bool {
    if last.is_empty() || deadline.is_empty() {
        return false;
    }
    if last > deadline {
        return false; // 这届季后赛在大师赛开赛之后才结束，不是它的来源
    }
    let earliest = shift_day(deadline, -MASTERS_RANK_WINDOW_DAYS);
    last >= earliest.as_str()
}

pub(crate) fn final_rank_teams_before(ctx: &StableServerCtx<'_>, deadline: &str) -> Option<(String, Vec<usize>)> {
    if deadline.is_empty() {
        return None;
    }
    let mut best: Option<(String, Vec<usize>)> = None;
    for cid in sab_all_s_comps(ctx) {
        let Some(s_mids) = comp_mids(ctx, cid) else {
            continue;
        };
        let rank = final_rank_for_s_mids(ctx, &s_mids);
        if rank.len() < 10 {
            continue;
        }
        let Some(last) = playoff_last_day(ctx, &s_mids) else {
            continue;
        };
        // 太新（开赛后才结束）太旧（上一届）都不要，见 `rank_source_usable`。
        if !rank_source_usable(&last, deadline) {
            continue;
        }
        if best.as_ref().map_or(true, |(d, _)| last > *d) {
            best = Some((last, rank));
        }
    }
    best
}

/// 一个 S 容器的季后赛最后一天（`po_sids_*` / `po_aids_*` 里最晚的非 2099 有效比赛日期）。
pub(crate) fn playoff_last_day(ctx: &StableServerCtx<'_>, s_mids: &[usize]) -> Option<String> {
    let tag = *s_mids.first()?;
    let s_po = save_id_list(ctx, &format!("po_sids_{}", tag))?;
    let a_po = save_id_list(ctx, &format!("po_aids_{}", tag))?;
    s_po.iter()
        .chain(a_po.iter())
        .map(|&m| match_date(ctx, m))
        .filter_map(|d| {
            let day = d.get(..10)?;
            (!day.starts_with("2099")).then(|| day.to_string())
        })
        .max()
}

/// 某一届 5 月挑战者杯开赛前**刚打完**的 CN 春季完整名次 1-18。
///
/// 顺序严格按官方口径：
///   1-10 名：春季统一季后赛最终名次（`final_rank_teams_before`）；
///   11-12 名：A 组第 5、6 名（`po_a_{tag}` 快照）；
///   13-18 名：B 组第三轮名次（`po_b_{tag}` 快照，老存档退回同年春季 B 组积分榜 + 真 KPL 队补齐）。
///
/// ⚠️ 必须凑满 18 支真 KPL 队（旧版只给 12 队）：0.8.0 东部挑战者杯共 16 队，其中
/// region 1 (CN1) + region 5 (B 组) 常合计占 8~11 席；大师赛已占 4~6 席，旧版 12 队
/// 排除大师赛后仅剩 6~8 队，少于东区 CN 席位数 → `masters_cn_map` 恒返回 `Mismatch`
/// 导致 5 月挑战者杯永远改不进去！补齐 13-18 名后池子有 12~14 队，必定覆盖全部席位。
pub(crate) fn cn_spring_rank_before(
    ctx: &StableServerCtx<'_>,
    deadline: &str,
) -> Option<(String, Vec<usize>)> {
    let (source, mut rank) = final_rank_teams_before(ctx, deadline)?;
    let fillers: HashSet<usize> = filler_ids(ctx).into_iter().collect();
    let mut push_unique = |t: usize| {
        if !fillers.contains(&t) && !rank.contains(&t) {
            rank.push(t);
        }
    };
    for cid in sab_all_s_comps(ctx) {
        let Some(s_mids) = comp_mids(ctx, cid) else {
            continue;
        };
        if playoff_last_day(ctx, &s_mids).as_deref() != Some(source.as_str()) {
            continue;
        }
        let tag = s_mids[0];
        if let Some(a) = save_id_list(ctx, &format!("po_a_{}", tag)) {
            if a.len() >= 6 {
                push_unique(a[4]);
                push_unique(a[5]);
            }
        }
        if let Some(b) = save_id_list(ctx, &format!("po_b_{}", tag)) {
            for t in b {
                push_unique(t);
            }
        } else {
            // 老存档无 `po_b_{tag}`：按同年春季 TACJ (B 组) 积分榜补 13-18 名。
            let src_year = source.get(..4);
            let mut b_best: Option<usize> = None;
            for bcid in league_comp_ids(ctx) {
                if comp_league_name(ctx, bcid).as_deref() != Some("TACJ") {
                    continue;
                }
                if ctx
                    .record_get_string(RecordKindV1::LeagueCompetition, bcid, "league_type")
                    .as_deref()
                    != Some("Spring")
                {
                    continue;
                }
                if let (Some(sy), Some(by)) = (src_year, comp_year(ctx, bcid)) {
                    if by.as_str() != sy {
                        continue;
                    }
                }
                b_best = Some(b_best.map_or(bcid, |old| old.max(bcid)));
            }
            if let Some(bcid) = b_best {
                for row in standings_ranked(ctx, bcid) {
                    push_unique(row.team);
                }
            }
        }
        break;
    }
    // 终极兜底：先确保全部 18 支真 KPL 队都在列表尾部，再追加 K甲（TACJ2）排名队作最后防线，
    // 绝不因极端席位分配（CN+K甲 超过 18 席）触发 Mismatch。
    for t in all_real_kpl_team_ids(ctx) {
        push_unique(t);
    }
    for t in kgl_fallback_teams(ctx) {
        push_unique(t);
    }
    Some((source, rank))
}

/// K甲（`TACJ2`）真实战队列表（按最新 K甲 积分榜排序 + 其余 K甲 队兜底，排除 S/A/B 席位队与挂名队）。
pub(crate) fn kgl_fallback_teams(ctx: &StableServerCtx<'_>) -> Vec<usize> {
    let Some(kgl_lid) = league_id_by_name(ctx, "TACJ2") else {
        return Vec::new();
    };
    let mut out: Vec<usize> = Vec::new();
    if let Some(kgl_cid) = seat_kgl_comp(ctx) {
        for t in seat_kgl_ranked(ctx, kgl_cid, kgl_lid) {
            if !out.contains(&t) {
                out.push(t);
            }
        }
    }
    let mut rest: Vec<usize> = ctx
        .record_ids(RecordKindV1::Team)
        .into_iter()
        .filter(|&t| {
            !out.contains(&t)
                && team_league(ctx, t) == Some(kgl_lid)
                && !seat_is_real(seat_of(ctx, t))
                && seat_of(ctx, t) != Seat::Filler12
        })
        .collect();
    rest.sort_unstable();
    out.extend(rest);
    out
}

/// 所有 CN 的 S 组（TACC）容器 id，**含已结束的历史届**。
///
/// `sab_comps` 只给「当前正在打的那届」，而算某届大师赛的名次需要的是
/// **已经打完的历史那届**，所以这里要全部列出来，由调用方按日期挑。
///
/// ⚠️ **不能用 `comp_league_name` / `League.competitions` 反查**：那条链实测
/// 会停在上一届（本文件 `make_sab_r6`、`maybe_reset_rounds` 两处都有同样警告）。
/// 2026-12-03 存档里 `kpl_diag_season` 的 `cn_d1_competitions=[1]` 与之吻合，
/// 但**它本身不能当证据**：那个函数只返回未 finalize 的容器，`[1]` 只说明
/// cid=1（2026 春季）是唯一没 finalize 的一届。真正的理由在 `make_sab_r6` /
/// `maybe_reset_rounds` 的注释里（引擎反查链是「当前联赛 → 当前届」，赛季滚动后
/// 不指向历史届）。若信了这条链去枚举历届 S 容器，就只会看到当前那一届，
/// 于是「2027 大师赛」被拿 2026 的名次去修 —— 比原本的 bug 更糟。
///
/// 改用这个 mod 自己的落盘键：每个赛季布置季后赛时都会写 `po_sids_{tag}` /
/// `po_aids_{tag}`，`tag` = 该届 S 容器第一场比赛 id（全局唯一的 Match id）。
/// 因此「比赛 id 列表 >= 45 且存在这两个键」精确等于「这是某一届 CN S 容器」，
/// 且**不依赖任何可能在赛季滚动后失效的反查链**。
/// （没有这两个键的容器本来也算不出名次 —— `final_rank_for_s_mids` 同样要读
/// 它们，所以按此过滤不丢任何有用信息。）
pub(crate) fn sab_all_s_comps(ctx: &StableServerCtx<'_>) -> Vec<usize> {
    // 跨 tick 缓存：命中条件是「LeagueCompetition id 集合没变」。
    let now_ids: Vec<usize> = ctx.record_ids(RecordKindV1::LeagueCompetition);
    let cached = lock_played().all_s_comps.clone();
    if let Some((guard, out)) = cached {
        if sab_all_guard_matches(&guard, &now_ids) {
            return out;
        }
    }
    let mut out: Vec<usize> = now_ids
        .iter()
        .copied()
        .filter(|&cid| {
            let Some(mids) = comp_mids(ctx, cid) else {
                return false;
            };
            if mids.len() < 45 {
                return false;
            }
            let tag = mids[0];
            save_id_list(ctx, &format!("po_sids_{}", tag)).is_some()
                && save_id_list(ctx, &format!("po_aids_{}", tag)).is_some()
        })
        .collect();
    out.sort_unstable();
    out.dedup();
    lock_played().all_s_comps = Some((now_ids, out.clone()));
    out
}

/// 纯判定：缓存的守卫 id 集合与当前是否一致（顺序无关）。
pub(crate) fn sab_all_guard_matches(guard: &[usize], now: &[usize]) -> bool {
    let mut a = guard.to_vec();
    let mut b = now.to_vec();
    a.sort_unstable();
    b.sort_unstable();
    a.dedup();
    b.dedup();
    a == b
}

/// 只取 `"<num>":` 形式的对象键（team_seeds 的 key 就是 team id；value 是种子号）。
pub(crate) fn json_num_keys(json: &str) -> Vec<usize> {
    let b = json.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < b.len() {
        if b[i] == b'"' {
            let mut j = i + 1;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            if j > i + 1 && j + 1 < b.len() && b[j] == b'"' && b[j + 1] == b':' {
                if let Ok(v) = json[i + 1..j].parse::<usize>() {
                    out.push(v);
                }
            }
        }
        i += 1;
    }
    out
}

/// 挂名队不许买人：把它们的转会预算和工资预算清零。
///
/// 挂名队（TCG / ZQ / DSM 这类）只是凑数的空壳，队伍数据里有 `transfer_budget`
/// 和 `salary_budget` 两个字段。引擎的 AI 会在转会期拿着预算去抢真 KPL 队的
/// 选手，导致玩家开档后看到「自己的首发被挂名队买走了」。清零后它们出不起价，
/// 转会窗口里就不会再出现在候选人的报价列表里。
///
/// 每个 management tick 都查一遍：赛季滚动 / 赞助结算后引擎可能把预算写回来。
/// 所有「名字是挂名队名」的 Team id（跨 tick 缓存）。
///
/// ⚠️ **不能写成 `lock_played().filler_ids.get_or_insert_with(|| …team_name…)`** ——
/// 闭包在持锁期间运行，而 `team_name()` 内部也要 `lock_tick()` ⇒ 同线程重入
/// 那个 `std::sync::Mutex` 会直接死锁（2026-11-28 实测：读档卡死/崩溃）。
/// 必须先算完（不持锁）再写回去。
pub(crate) fn filler_ids(ctx: &StableServerCtx<'_>) -> Vec<usize> {
    if let Some(v) = lock_played().filler_ids.clone() {
        return v;
    }
    let v: Vec<usize> = ctx
        .record_ids(RecordKindV1::Team)
        .into_iter()
        .filter(|&t| seat_of(ctx, t) == Seat::Filler12)
        .collect();
    lock_played().filler_ids = Some(v.clone());
    v
}

pub(crate) fn block_filler_transfers(ctx: &mut StableServerCtx<'_>) {
    // ⚠️ **每帧全扫 120 个 Team 是「推档慢」的主因之一**（2026-11-28 实测：
    // 单这一项 216~338ms/帧，占整帧 60%~70%）。
    //
    // 慢的原因：`is_filler_team(&team_name(...))` 对每个 Team 各读一次名字，
    // 读档/新 tick 的读取缓存是空的 ⇒ 120 次 FFI，之后 12 个挂名队再各读 2 个 i64。
    //
    // 但这件事的**结果在一个赛季内是稳定的**：挂名队 id 不会变，预算清零一次
    // 就一直是 0。所以把「哪些队是 CN 挂名队」缓存下来（per-tick 缓存，跟着
    // `cache_clear` 一起失效 —— 赛季重建换队后必须重算），并且**只在真的需要
    // 改的时候才读预算**：先用一次轻量探测确认这队预算非 0 才动手。
    // `filler_ids(ctx)` 本身就是经过 `seat_of == Seat::Filler` 过滤的 CN 挂名队集合，
    // 这里不再重复调 `is_cn_filler`（否则每 tick 会再次触发 `seat_of` / 队名 / 信号扫描）。
    let teams = filler_ids(ctx);
    for t in teams {
        // 0 = 出不起任何报价。负数不写，避免引擎把它当成「欠债」触发别的逻辑。
        // 先读再写：预算已经是 0 就不要写 —— 写会把记录标脏，引擎每 tick 都要
        // 重新持久化，这是「推挡慢」的一个来源。
        for field in ["transfer_budget", "salary_budget"] {
            let cur = ctx.team_get_i64(t, field);
            if cur != Some(0) {
                rec_team_set_i64(ctx, t, field, 0);
            }
        }
    }
}

/// CN 赛区的挂名队。
///
/// ⚠️ 判定必须是**白名单**（队名在 12 个挂名名单里），不能是「非真队即挂名」的
/// 黑名单。0.7.0 起开档多了 `Expansion`（在二级联赛新建一支空阵容队），玩家
/// 自己的新队既不在 18 真队里也不在 12 挂名里 —— 用黑名单会把它当成挂名队，害
/// 它买不了人、还会被下面的 K甲 归位逻辑一脚踢下二级联赛。
///
/// 联赛 id 也不再硬编码：用名字查（`TACC/TACC2/TACJ` = S/A/B，`TACJ2` = K甲），
/// 免得游戏内部记录顺序变化后整条判定失效。
pub(crate) fn is_cn_filler(ctx: &StableServerCtx<'_>, t: usize) -> bool {
    team_in_cn_league(ctx, t) && seat_of(ctx, t) == Seat::Filler12
}

/// 队伍所属联赛的**名字**（TACC / TACC2 / TACJ / TACJ2 / TACK …）。
#[allow(dead_code)]
pub(crate) fn comp_league_name_of_team(ctx: &StableServerCtx<'_>, t: usize) -> Option<String> {
    let lid = team_league(ctx, t)?;
    ctx.record_get_string(RecordKindV1::League, lid, "name")
}

/// 一次性替换 JSON 对象里 `"<old>":` 的键（不会链式替换）。只替换深度 >= min_depth
/// 的键——groups 里第 1 层是小组下标（"0".."3"），第 2 层才是 team id。
pub(crate) fn json_swap_keys(json: &str, map: &[(usize, usize)], min_depth: usize) -> String {
    let mut out = String::with_capacity(json.len());
    let mut depth = 0usize;
    let mut i = 0usize;
    while i < json.len() {
        let b = json.as_bytes()[i];
        if b == b'{' {
            depth += 1;
            out.push('{');
            i += 1;
            continue;
        }
        if b == b'}' {
            depth = depth.saturating_sub(1);
            out.push('}');
            i += 1;
            continue;
        }
        if b == b'"' {
            // 先尝试数字键（允许引号与冒号间出现可选空白）
            let mut j = i + 1;
            while j < json.len() && json.as_bytes()[j].is_ascii_digit() {
                j += 1;
            }
            if j > i + 1 && j < json.len() && json.as_bytes()[j] == b'"' {
                let mut colon = j + 1;
                while colon < json.len() && json.as_bytes()[colon].is_ascii_whitespace() {
                    colon += 1;
                }
                if colon < json.len() && json.as_bytes()[colon] == b':' {
                    let old = json[i + 1..j].parse::<usize>().ok();
                    if depth >= min_depth {
                        if let Some(old) = old {
                            if let Some((_, new)) = map.iter().find(|(o, _)| *o == old) {
                                out.push('"');
                                out.push_str(&new.to_string());
                                out.push('"');
                                i = j + 1; // 引号后的空白与冒号留给后续轮原样拷贝
                                continue;
                            }
                        }
                    }
                    out.push_str(&json[i..=colon]); // 含收尾引号、可选空白与冒号
                    i = colon + 1;
                    continue;
                }
            }
            // 普通字符串（含中文值及转义引号 `\"` / `\\`）：整段拷贝
            let mut j = i + 1;
            while j < json.len() {
                let ch = json.as_bytes()[j];
                if ch == b'\\' {
                    j = (j + 2).min(json.len());
                    continue;
                }
                if ch == b'"' {
                    break;
                }
                j += 1;
            }
            if j < json.len() {
                out.push_str(&json[i..=j]);
                i = j + 1;
            } else {
                out.push_str(&json[i..]);
                i = json.len();
            }
            continue;
        }
        let ch_len = json[i..].chars().next().map_or(1, |c| c.len_utf8());
        out.push_str(&json[i..i + ch_len]);
        i += ch_len;
    }
    out
}

/// 一次性替换 `"Normal":<old>` 里的队 id（team1/team2）。
pub(crate) fn json_swap_teams(json: &str, map: &[(usize, usize)]) -> String {
    const NEEDLE: &str = "\"Normal\":";
    let mut out = String::with_capacity(json.len());
    let mut i = 0usize;
    while i < json.len() {
        if json[i..].starts_with(NEEDLE) {
            let after_colon = i + NEEDLE.len();
            let mut start = after_colon;
            while start < json.len() && json.as_bytes()[start].is_ascii_whitespace() {
                start += 1;
            }
            let mut j = start;
            while j < json.len() && json.as_bytes()[j].is_ascii_digit() {
                j += 1;
            }
            if j > start {
                if let Ok(old) = json[start..j].parse::<usize>() {
                    out.push_str(&json[i..start]);
                    match map.iter().find(|(o, _)| *o == old) {
                        Some((_, new)) => out.push_str(&new.to_string()),
                        None => out.push_str(&json[start..j]),
                    }
                    i = j;
                    continue;
                }
            }
        }
        let ch_len = json[i..].chars().next().map_or(1, |c| c.len_utf8());
        out.push_str(&json[i..i + ch_len]);
        i += ch_len;
    }
    out
}

/// 纯判定：`done`（上次确认「全部容器已开打」时的 id 集合）是否仍然对应当前集合。
pub(crate) fn swap_fillers_cached(done: &[usize], now: &[usize]) -> bool {
    done == now
}

/// 两个杯赛容器是否属于同一国际赛事窗口（开赛日相差 ≤ 60 天；任一缺日期则保守视为同窗）。
pub(crate) fn cups_in_same_window(a: Option<&str>, b: Option<&str>) -> bool {
    match (a, b) {
        (Some(da), Some(db)) if !da.is_empty() && !db.is_empty() => {
            da >= shift_day(db, -MASTERS_RANK_WINDOW_DAYS).as_str()
                && da <= shift_day(db, MASTERS_RANK_WINDOW_DAYS).as_str()
        }
        _ => true,
    }
}

pub(crate) fn maybe_swap_cup_fillers(ctx: &mut StableServerCtx<'_>) {
    if !SWAP_CUP_FILLERS {
        return;
    }
    let tc_ids: Vec<usize> = tour_comp_ids(ctx);
    let done_snap = lock_played().swap_fillers_done.clone();
    if let Some(done) = done_snap {
        if swap_fillers_cached(&done, &tc_ids) {
            return;
        }
    }
    let default_rank = final_rank_teams(ctx);
    // ⚠️ 年总（Champions）容器**绝对不能**参与这里的「挂名队洗牌」。
    let champions: std::collections::HashSet<usize> = champions_comps(ctx).into_iter().collect();
    let masters_set: std::collections::HashSet<usize> = masters_comps(ctx).into_iter().collect();
    let mut tids: Vec<usize> = tc_ids
        .iter()
        .copied()
        .filter(|t| !champions.contains(t))
        .collect();
    // ⚠️ **优先级排序（致命根因修复）**：在 data_setting 中 Challengers E 的 Tournament id=0、
    // Masters id=2，导致 Challengers E 的 cid 小于 Masters。旧代码只按 `tids.sort_unstable()`，
    // 先把 KPL 强队/冠军塞进 Challengers E，随后把 Masters 里的同一强队当成「重复队」踢掉！
    // 必须强制让 Masters 永远排在 Challengers 之前处理。
    tids.sort_by_key(|&cid| (if masters_set.contains(&cid) { 0u8 } else { 1u8 }, cid));
    if tids.is_empty() {
        return;
    }

    struct Seat {
        tid: usize,
        teams: Vec<usize>,
        gms: Vec<usize>,
        tms: Vec<usize>,
        first_day: Option<String>,
        editable: bool,
    }
    let mut seats: Vec<Seat> = Vec::new();
    for &tid in &tids {
        let Some(seeds_json) =
            ctx.record_get_json(RecordKindV1::TournamentCompetition, tid, "team_seeds")
        else {
            continue;
        };
        let teams = json_num_keys(&seeds_json);
        if teams.is_empty() {
            continue;
        }
        let gms = ctx
            .record_get_json(RecordKindV1::TournamentCompetition, tid, "group_matches")
            .map(|j| parse_ids(&j))
            .unwrap_or_default();
        let tms = ctx
            .record_get_json(
                RecordKindV1::TournamentCompetition,
                tid,
                "tournament_matches",
            )
            .map(|j| parse_ids(&j))
            .unwrap_or_default();
        let fin = ctx
            .record_get_json(RecordKindV1::TournamentCompetition, tid, "finalized")
            .as_deref()
            == Some("true");
        let started = fin || gms.iter().chain(tms.iter()).any(|&m| is_played(ctx, m));
        let first_day = comp_first_day(ctx, tid);
        seats.push(Seat {
            tid,
            teams,
            gms,
            tms,
            first_day,
            editable: !started,
        });
    }
    if seats.is_empty() {
        return;
    }

    let all_real = all_real_kpl_team_ids(ctx);
    // ⚠️ **按同期赛事窗口独立去重（修复第二年起跨年串台）**：
    // 旧代码把去年已打完的大师赛/挑战者杯全放进同一个 `assigned`，导致第二年凡去年打过
    // 国际赛的 KPL 强队都被当成「重复队」踢出今年大师赛和挑战者杯！
    // 现在只与「开赛日相差 ≤ 60 天（同一国际赛事窗口）」的杯赛做去重。
    for idx in 0..seats.len() {
        if !seats[idx].editable {
            continue;
        }
        let cur_day = seats[idx].first_day.clone();
        let seat_rank: Vec<usize> = cur_day
            .as_deref()
            .and_then(|d| final_rank_teams_before(ctx, d).map(|(_, r)| r))
            .filter(|r| r.len() == 10)
            .unwrap_or_else(|| default_rank.clone());
        if seat_rank.len() != 10 {
            continue;
        }
        // 同窗口所有杯赛已经占用的队（用于挑选未参任何同窗杯赛的候补真队）。
        let mut window_used: HashSet<usize> = HashSet::new();
        // 同窗口内「优先级更高（已先处理或已开打）」的杯赛占用的队（用于识别跨杯重复队）。
        let mut higher_assigned: HashSet<usize> = HashSet::new();
        for (j, other) in seats.iter().enumerate() {
            if !cups_in_same_window(cur_day.as_deref(), other.first_day.as_deref()) {
                continue;
            }
            for &t in &other.teams {
                window_used.insert(t);
            }
            if j < idx || (!other.editable && j != idx) {
                for &t in &other.teams {
                    higher_assigned.insert(t);
                }
            }
        }
        let is_masters = masters_set.contains(&seats[idx].tid);
        let mut cands: Vec<usize> = Vec::new();
        // 挑战者杯替补优先从 5-10 名起挑（把前 4 留给尚未抽签的大师赛），最后再兜底前 4 与其余真队。
        let ordered_rank: Vec<usize> = if is_masters || seat_rank.len() <= 4 {
            seat_rank.clone()
        } else {
            seat_rank[4..]
                .iter()
                .chain(seat_rank[..4].iter())
                .copied()
                .collect()
        };
        let kgl_fb = kgl_fallback_teams(ctx);
        for &t in ordered_rank.iter().chain(all_real.iter()).chain(kgl_fb.iter()) {
            if !window_used.contains(&t) && !cands.contains(&t) {
                cands.push(t);
            }
        }

        let mut ci = 0usize;
        let mut map: Vec<(usize, usize)> = Vec::new();
        for &t in &seats[idx].teams {
            let dup = (seat_is_real(seat_of(ctx, t)) || team_is_cn(ctx, t))
                && higher_assigned.contains(&t);
            if !(is_cn_filler(ctx, t) || dup) {
                continue;
            }
            let Some(&new_t) = cands.get(ci) else {
                break;
            };
            ci += 1;
            map.push((t, new_t));
        }
        if map.is_empty() {
            continue;
        }

        let tid = seats[idx].tid;
        for (field, min_depth) in [
            ("team_seeds", 1usize),
            ("groups", 1usize),
            ("statistics", 1usize),
        ] {
            let Some(cur) =
                ctx.record_get_json(RecordKindV1::TournamentCompetition, tid, field)
            else {
                continue;
            };
            let want = json_swap_keys(&cur, &map, min_depth);
            if want != cur {
                rec_set_json(ctx, RecordKindV1::TournamentCompetition, tid, field, &want);
            }
        }
        for &m in seats[idx].gms.iter().chain(seats[idx].tms.iter()) {
            for field in ["team1", "team2"] {
                let Some(cur) = ctx.record_get_json(RecordKindV1::Match, m, field) else {
                    continue;
                };
                let want = json_swap_teams(&cur, &map);
                if want != cur {
                    match_set_side_json(ctx, m, field, &want);
                }
            }
        }
        for x in seats[idx].teams.iter_mut() {
            if let Some((_, n)) = map.iter().find(|(o, _)| *o == *x) {
                *x = *n;
            }
        }
    }
    if seats.iter().all(|s| !s.editable) {
        lock_played().swap_fillers_done = Some(tc_ids);
    }
}

/// 把资格赛算出的 16 队**真正写进年总容器**，让引擎的抽签/小组赛用的是这份名单，
/// 而不是它自己按名次选的队。
///
/// **此前的问题**：`maybe_qualification` ⑤ 只把 16 队存进 `qual_teams_{tag}`，
/// 全库没有任何读者 —— 于是「算出来的 16 队」从没交给游戏，年总参赛队仍由引擎
/// 抽签决定。这是「只写不读」的空转。
///
/// 做法：拿年总容器（Champions 的 TournamentCompetition）当前 16 队，与
/// `qual_teams_{tag}` 做**最小改动**替换（见 `pair_cup_replacements`），把
/// `team_seeds` / `groups` / `statistics` 的队 id 键和组内比赛 `team1/team2`
/// 整体改名。分路情况（几组、每组几队）沿用引擎抽签的结果，只换「谁在这里」。
///
/// 安全闸：任何一场小组/淘汰赛已打完、或整届已 finalized ⇒ 绝不动（改了等于篡改
/// 战绩），本季记 skip。每季一次（`final16_{tag}` 幂等键）。
pub(crate) const WRITE_FINAL16: bool = true;

/// 年总写队开关的存档键前缀（后缀 = 本季 tag，与资格赛同一套赛季标识）。
pub(crate) const FINAL16_PREFIX: &str = "final16_";

/// 解析杯赛容器 `groups` 字段（形如 `[{"3":{...},"1":{...},"4":{...},"8":{...}}, ...]`）
/// 为 4 组 × 4 队矩阵。格式不符或有重复队返回 `None`。
pub(crate) fn parse_cup_groups(json: &str) -> Option<[[usize; 4]; 4]> {
    let b = json.as_bytes();
    let mut depth = 0usize;
    let mut in_str = false;
    let mut i = 0usize;
    let mut groups: Vec<[usize; 4]> = Vec::with_capacity(4);
    let mut cur: Vec<usize> = Vec::new();
    let mut seen: HashSet<usize> = HashSet::with_capacity(16);
    while i < b.len() {
        let c = b[i];
        if in_str {
            if c == b'\\' {
                i += 2;
                continue;
            }
            if c == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if c == b'{' {
            depth += 1;
            if depth == 1 {
                cur.clear();
            }
            i += 1;
            continue;
        }
        if c == b'}' {
            if depth == 1 {
                if cur.len() != 4 {
                    return None;
                }
                groups.push([cur[0], cur[1], cur[2], cur[3]]);
            }
            depth = depth.saturating_sub(1);
            i += 1;
            continue;
        }
        if c == b'"' {
            if depth == 1 {
                let mut j = i + 1;
                while j < b.len() && b[j].is_ascii_digit() {
                    j += 1;
                }
                if j > i + 1 && j < b.len() && b[j] == b'"' {
                    let mut colon = j + 1;
                    while colon < b.len() && b[colon].is_ascii_whitespace() {
                        colon += 1;
                    }
                    if colon < b.len() && b[colon] == b':' {
                        let tid = json[i + 1..j].parse::<usize>().ok()?;
                        if !seen.insert(tid) {
                            return None;
                        }
                        cur.push(tid);
                        i = colon + 1;
                        continue;
                    }
                }
            }
            in_str = true;
            i += 1;
            continue;
        }
        i += 1;
    }
    if groups.len() == 4 && seen.len() == FINAL_TEAMS {
        Some([groups[0], groups[1], groups[2], groups[3]])
    } else {
        None
    }
}

/// 纯逻辑：给定年总容器当前 4 个小组 `cur_groups` 与资格赛定稿的 `final16`
/// （其中 `final16[0..8]` = 年总积分榜前 8 直进队，`final16[0]` 榜一、`final16[1]` 榜二；
/// `final16[8..16]` = 资格赛晋级 8 队），在尽量保留引擎原始随机抽签落位的前提下，
/// 产出一张 16 槽位同时双射置换表 `Vec<(old_tid, new_tid)>`，使得置换后的 4 个小组：
///   ① 集合恰好等于 `final16`（无重复、无遗漏）；
///   ② **每个小组恰好有 2 支直进 8 强队 + 2 支资格赛晋级队**；
///   ③ **年总积分榜第 1 名与第 2 名绝不在同一小组**。
pub(crate) fn plan_champions_group_map(
    cur_groups: &[[usize; 4]; 4],
    final16: &[usize],
) -> Option<Vec<(usize, usize)>> {
    if final16.len() != FINAL_TEAMS {
        return None;
    }
    let fset: HashSet<usize> = final16.iter().copied().collect();
    if fset.len() != FINAL_TEAMS {
        return None;
    }
    let mut flat_old = Vec::with_capacity(FINAL_TEAMS);
    for g in cur_groups {
        for &t in g {
            flat_old.push(t);
        }
    }
    let oset: HashSet<usize> = flat_old.iter().copied().collect();
    if oset.len() != FINAL_TEAMS {
        return None;
    }

    // 阶段 A：先把不在 final16 里的旧队一对一替换成缺席的 final16 队，保留已在位队伍原组别。
    let base_map = pair_cup_replacements(&flat_old, final16)?;
    let mut target = *cur_groups;
    for g in &mut target {
        for slot in g.iter_mut() {
            if let Some(&(_, new_t)) = base_map.iter().find(|&&(o, _)| o == *slot) {
                *slot = new_t;
            }
        }
    }

    let direct8 = &final16[..DIRECT_RANK_HI];
    let top1 = direct8[0];
    let top2 = direct8[1];
    let dset: HashSet<usize> = direct8.iter().copied().collect();

    // 阶段 B：微调使每组恰好 2 支直进队 + 2 支资格赛晋级队。
    for _ in 0..FINAL_TEAMS {
        let mut counts = [0usize; 4];
        for (gi, g) in target.iter().enumerate() {
            counts[gi] = g.iter().filter(|t| dset.contains(t)).count();
        }
        let Some(g_over) = (0..4).find(|&gi| counts[gi] > 2) else {
            break;
        };
        // 若榜一和榜二恰同在超标组，优先把榜二移出去，顺手解决同组冲突；否则优先移非榜一榜二的直进队。
        let both_top_here = target[g_over].contains(&top1) && target[g_over].contains(&top2);
        let s_over = if both_top_here {
            target[g_over].iter().position(|&t| t == top2)?
        } else {
            (0..4)
                .rev()
                .find(|&si| {
                    let t = target[g_over][si];
                    dset.contains(&t) && t != top1 && t != top2
                })
                .or_else(|| (0..4).rev().find(|&si| dset.contains(&target[g_over][si])))?
        };
        let moving = target[g_over][s_over];
        // 挑一个直进不足 (<2) 的目标组；若移动的是榜一/榜二，优先避开另一方所在组。
        let g_under = (0..4)
            .find(|&gi| {
                counts[gi] < 2
                    && !((moving == top2 && target[gi].contains(&top1))
                        || (moving == top1 && target[gi].contains(&top2)))
            })
            .or_else(|| (0..4).find(|&gi| counts[gi] < 2))?;
        let s_under = (0..4)
            .rev()
            .find(|&si| !dset.contains(&target[g_under][si]))?;
        let tmp = target[g_over][s_over];
        target[g_over][s_over] = target[g_under][s_under];
        target[g_under][s_under] = tmp;
    }

    // 阶段 C：确保年总积分榜第 1 与第 2 不在同一组（直进换直进，保持每组 2 直进不变）。
    let g1 = (0..4).find(|&gi| target[gi].contains(&top1))?;
    let g2 = (0..4).find(|&gi| target[gi].contains(&top2))?;
    if g1 == g2 {
        let s2 = target[g1].iter().position(|&t| t == top2)?;
        let g_other = (g1 + 1) % 4;
        let s_other = (0..4)
            .rev()
            .find(|&si| dset.contains(&target[g_other][si]))?;
        let tmp = target[g1][s2];
        target[g1][s2] = target[g_other][s_other];
        target[g_other][s_other] = tmp;
    }

    // 阶段 D：按 16 个槽位生成同时置换双射。
    let mut map = Vec::new();
    for gi in 0..4 {
        for si in 0..4 {
            let o = cur_groups[gi][si];
            let n = target[gi][si];
            if o != n {
                map.push((o, n));
            }
        }
    }
    Some(map)
}
/// 返回需要改名的 `(旧队, 新队)` 映射。两边都在的队**保持不动**（最小改动：
/// 已在正确位置的队再换一遍只会徒增写入/脏标记）。
///
/// 数量不符、`new` 里有重复、或可换/待补数量对不上 ⇒ `None`（调用方跳过）。
pub(crate) fn pair_cup_replacements(old: &[usize], new: &[usize]) -> Option<Vec<(usize, usize)>> {
    if old.is_empty() || old.len() != new.len() {
        return None;
    }
    let news: std::collections::HashSet<usize> = new.iter().copied().collect();
    if news.len() != new.len() {
        return None; // new 里有重复，无法一一对应
    }
    let oldset: std::collections::HashSet<usize> = old.iter().copied().collect();
    // 容器里要换掉的（不在 new 里），按旧顺序；new 里容器还没有的，按 new 顺序。
    let stale: Vec<usize> = old.iter().copied().filter(|t| !news.contains(t)).collect();
    let missing: Vec<usize> = new.iter().copied().filter(|t| !oldset.contains(t)).collect();
    if stale.len() != missing.len() {
        return None;
    }
    Some(stale.into_iter().zip(missing).collect())
}

pub(crate) fn maybe_write_final16(ctx: &mut StableServerCtx<'_>) {
    if !WRITE_FINAL16 {
        return;
    }
    // 本季 tag：**必须和资格赛同一个**。`qual_teams_{tag}` 是资格赛布置时用它的
    // tag 写的（tag = 布置那一刻的 S 容器首场 id）；年总写队如果自己算 `s_mids[0]`，
    // 容器重建 / Match id 复用后就会取到另一个 id —— 实测 2026-11-28 这份档：
    // 资格赛写在 `qual_teams_1355`，这里算出 98 ⇒ 永远「等资格赛定稿」，
    // 一年白跑。和 `maybe_qualification` 用同一套反查（先看已布置的 tag）。
    let tag = current_qual_tag(ctx).or_else(|| {
        sab_comps(ctx)
            .or_else(|| sab_comps_all(ctx))
            .and_then(|c| comp_mids(ctx, c.s))
            .and_then(|v| v.first().copied())
    });
    let Some(tag) = tag else {
        return;
    };
    let all_champs = champions_comps(ctx);
    let wait_hit = lock_played()
        .final16_wait_sig
        .as_ref()
        .map_or(false, |(t, ids)| *t == tag && *ids == all_champs);
    if wait_hit {
        return;
    }
    let key = format!("{FINAL16_PREFIX}{}", tag);
    if ctx.save_get_string(&key).is_some() {
        lock_played().final16_wait_sig = Some((tag, all_champs));
        return; // 本季已处理（done 或 skip）
    }
    // 资格赛必须已定稿（写出了 16 队名单）。
    let Some(final16) = save_id_list(ctx, &format!("{QUAL_SLOT_PREFIX}teams_{}", tag)) else {
        save_diag_if_changed(ctx, "kpl_diag_final16", &format!("tag={tag} 等资格赛定稿"));
        lock_played().final16_wait_sig = Some((tag, all_champs));
        return;
    };
    if final16.len() != FINAL_TEAMS {
        return;
    }

    let target_year = qual_tag_year(ctx, tag).or_else(|| current_season_year(ctx));
    let comps = current_season_champions_comps(ctx, target_year.as_deref());
    if comps.is_empty() {
        // 当年年总容器还没抽签建出来，下次再来（只记诊断，不写 skip 键）。
        save_diag_if_changed(ctx, "kpl_diag_final16", &format!("tag={tag} 等年总容器抽签建立"));
        lock_played().final16_wait_sig = Some((tag, all_champs));
        return;
    }
    // ⚠️ **要对每个年总容器都写，不能命中第一个就 return。**
    //
    // 实测 2026-11-28：改期把 cid3 推到 12-09 后，引擎在 11-27 抽签时又建了
    // cid6（`Tournament 3.competitions = [3, 6]`），两个容器各有一届 24 场小组赛。
    // 旧写法在 cid3（已和 final16 一致）就 `return`，cid6 永远轮不到 —— 而
    // cid6 才是引擎本届实际在用的那套，结果就是「写对了没人打、要打的没写对」。
    // 所以这里逐个容器独立处理，全部处理完才落 `done`。
    // 同一届年总可能被引擎建成多个容器（实测 `[3, 6]`）。只保留**最后建的那个**
    // （cid 最大 = 引擎最近一次抽签的结果），其余容器的本届小组赛作废。
    let keeper = pick_champions_keeper(&comps);
    let mut wrote = 0usize;
    let mut skipped_started = false;
    let mut written_cids: Vec<usize> = Vec::new();
    for &cid in &comps {
        // 非保留容器：不写队，只把它的**未打**小组赛作废（见下面的废弃段）。
        if Some(cid) != keeper {
            continue;
        }
        let Some(seeds_json) =
            ctx.record_get_json(RecordKindV1::TournamentCompetition, cid, "team_seeds")
        else {
            continue;
        };
        let cur_teams = json_num_keys(&seeds_json);
        if cur_teams.len() != FINAL_TEAMS {
            continue;
        }
        let gms = ctx
            .record_get_json(RecordKindV1::TournamentCompetition, cid, "group_matches")
            .map(|j| parse_ids(&j))
            .unwrap_or_default();
        let tms = ctx
            .record_get_json(
                RecordKindV1::TournamentCompetition,
                cid,
                "tournament_matches",
            )
            .map(|j| parse_ids(&j))
            .unwrap_or_default();
        let fin = ctx
            .record_get_json(RecordKindV1::TournamentCompetition, cid, "finalized")
            .as_deref()
            == Some("true");
        // 已经开打（含已打出至少 1 小局回放）或已 finalize ⇒ 不能改。
        let started = fin || gms.iter().chain(tms.iter()).any(|&m| match_has_any_set(ctx, m));
        if started {
            skipped_started = true;
            continue;
        }
        let groups_opt = ctx
            .record_get_json(RecordKindV1::TournamentCompetition, cid, "groups")
            .and_then(|gj| parse_cup_groups(&gj));
        let map_opt = match groups_opt {
            Some(cg) => plan_champions_group_map(&cg, &final16),
            None => pair_cup_replacements(&cur_teams, &final16),
        };
        let Some(map) = map_opt else {
            continue;
        };
        // 记录该容器绑定的直进 8 强与 16 强名单，供年总大名单与大师轮换直接按容器核查。
        save_champ_direct8_meta(ctx, cid, &final16);
        if map.is_empty() {
            // 保留容器名单与分组均已合规：记入保留名单，让下面只废弃**其它**容器。
            ctx.save_set_string(&format!("{CHAMP_SEED_VER_PREFIX}{cid}"), "1");
            written_cids.push(cid);
            continue;
        }
        // 写回：team_seeds / groups / statistics 的队 id 键（第 1 层），
        // 以及组内比赛的 team1/team2。与 `maybe_swap_cup_fillers` 同一套改写。
        for (field, min_depth) in [
            ("team_seeds", 1usize),
            ("groups", 1usize),
            ("statistics", 1usize),
        ] {
            let Some(cur) =
                ctx.record_get_json(RecordKindV1::TournamentCompetition, cid, field)
            else {
                continue;
            };
            let want = json_swap_keys(&cur, &map, min_depth);
            if want != cur {
                rec_set_json(ctx, RecordKindV1::TournamentCompetition, cid, field, &want);
            }
        }
        for &m in gms.iter().chain(tms.iter()) {
            for field in ["team1", "team2"] {
                let Some(cur) = ctx.record_get_json(RecordKindV1::Match, m, field) else {
                    continue;
                };
                let want = json_swap_teams(&cur, &map);
                if want != cur {
                    match_set_side_json(ctx, m, field, &want);
                }
            }
        }
        ctx.save_set_string(&format!("{CHAMP_SEED_VER_PREFIX}{cid}"), "1");
        wrote += map.len();
        written_cids.push(cid);
        let f16_msg = format!(
            "资格赛定稿的 {} 队已按「每组 2 支直进 8 强 + 榜一榜二不同组」写入年总容器 cid={cid}（调整 {} 席）。",
            FINAL_TEAMS,
            map.len()
        );
        for &tid in &all_real_kpl_team_ids(ctx) {
            ctx.news_push(tid, "年总参赛队与种子分组已定", &f16_msg, "KPL");
        }
    }
    if let Some(k) = keeper {
        if written_cids.contains(&k) {
            // 实测 2026-11-28 用户推档到 12-13 后确认：引擎对
            // `Tournament 3.competitions = [3, 6]` 里的**每个 cid 都独立开赛**，
            // 12-09~12-13 每天 6 场年总、48 场小组赛全在打，还实测出 6 处
            // 「同一支队同一天两场」。所以「挑引擎认的那个」这条路本来就不存在，
            // 只能**我们主动废掉一套**。
            //
            // 废弃动作放在 `maybe_discard_extra_champions`（有自己的版本键）——
            // 因为这里落 `done` 后就整段 return，会把还没打的多余场次永远漏掉。
            ctx.save_set_string(&key, "done");
            ctx.save_set_string(
                "kpl_diag_final16",
                &format!("tag={tag} 保留容器={k} 改写 {wrote} 支 done"),
            );
            // 年总容器刚写入 16 队时单次驱动大名单锁定与 AI 轮换策略（绝不在每 tick 循环里扫表）。
            sync_annual_rotation_if_needed(ctx, true);
        }
    }
    if ctx.save_get_string(&key).is_none() && skipped_started {
        // 所有能动的容器都已开打 ⇒ 本季作罢。
        ctx.save_set_string(&key, "skip");
        ctx.save_set_string(
            "kpl_diag_final16",
            &format!("tag={tag} 年总容器都已开打/已finalize ⇒ skip"),
        );
    }
    // 否则：容器都已经是 final16，或还没建出来 ⇒ 什么都不写，下次再来。
}

/// 同一届年总被引擎建成多个容器时，**只保留 `pick_champions_keeper` 选中的那个**，
/// 其余容器的本届小组赛送回 2099 孤儿区。
///
/// 为什么必须独立成一个函数（而不是塞在 `maybe_write_final16` 尾巴里）：
/// 写队那步有幂等键 `final16_{tag}`，一旦落成 `done` 就整段 `return`。
/// 实测 2026-11-28 的存档正是这种情况 —— `final16_1355=done`，
/// 而 cid6 还有 9 场小组赛排在 12-14~12-16 没打，永远废不掉，
/// 于是两套年总继续并行、一队一天两场。
/// 所以废弃逻辑要有**自己的版本键**，能独立于写队重新跑一次。
pub(crate) const DISCARD_EXTRA_CHAMP_VER: &str = "1";
pub(crate) const DISCARD_EXTRA_CHAMP_KEY: &str = "discard_extra_champ_ver";

pub(crate) fn maybe_discard_extra_champions(ctx: &mut StableServerCtx<'_>) {
    // 仅在「当前年份的年总容器」内部防引擎重复抽签（例如同年建了 [7, 8] 保留 7 弃 8）；
    // 绝不把去年的已完赛旧年总（如 [3(2026), 7(2027)]）算作重复而把今年唯一年总 7 扔进 2099！
    let target_year = current_season_year(ctx);
    let comps = current_season_champions_comps(ctx, target_year.as_deref());
    if comps.len() < 2 {
        return; // 当年最多 1 个年总容器（正常情况）⇒ 什么都不做
    }
    let done_hit = lock_played()
        .discard_champ_done
        .as_ref()
        .map_or(false, |d| *d == comps);
    if done_hit {
        return;
    }
    // 本档这一届的标识：用保留容器的首场小组赛 id 当 tag，跨季自然换新。
    let keeper = pick_champions_keeper(&comps);
    let Some(k) = keeper else {
        return;
    };
    let Some(gmj) = ctx.record_get_json(RecordKindV1::TournamentCompetition, k, "group_matches")
    else {
        return;
    };
    let kmids = parse_ids(&gmj);
    let Some(&tag) = kmids.first() else {
        return;
    };
    let key = format!("{}_{}", DISCARD_EXTRA_CHAMP_KEY, tag);
    if ctx.save_get_string(&key).as_deref() == Some(DISCARD_EXTRA_CHAMP_VER) {
        lock_played().discard_champ_done = Some(comps);
        return;
    }

    let mut dropped = 0usize;
    let mut kept_played = 0usize;
    for &other in &comps {
        if other == k {
            continue;
        }
        // 多余容器整届 finalized ⇒ 它是历史一届，不是本届重复，不碰。
        let fin = ctx
            .record_get_json(RecordKindV1::TournamentCompetition, other, "finalized")
            .as_deref()
            == Some("true");
        if fin {
            continue;
        }
        for field in ["group_matches", "tournament_matches"] {
            let Some(mj) =
                ctx.record_get_json(RecordKindV1::TournamentCompetition, other, field)
            else {
                continue;
            };
            for m in parse_ids(&mj) {
                if is_played(ctx, m) || match_has_any_set(ctx, m) {
                    kept_played += 1;
                    continue;
                }
                if park_unplayed_match(ctx, m) {
                    dropped += 1;
                }
            }
        }
    }

    ctx.save_set_string(&key, DISCARD_EXTRA_CHAMP_VER);
    lock_played().discard_champ_done = Some(comps);
    save_diag_if_changed(
        ctx,
        "kpl_diag_discard",
        &format!(
            "保留 cid={k} 废弃其它年总容器 {dropped} 场（已打 {} 场无法回退，保留）",
            kept_played
        ),
    );
}

// ====================== 挑战者杯选队 ======================
//
// 用户规则（2026-11-28 初定；2026-12-03 按季节分层；2026-12-18 再修订）：
//   - **队数跟着容器走，不写死**：0.8.0 实测容器共 38 场（24 小组 + 14 淘汰），
//     按 `team_seeds` 的键数取实际队数（用户：「游戏本身东部有几个队就按几个队来，
//     我记得是 16 支队」）。旧代码写死 8 队，和容器队数对不上 ⇒ `swap_slots_in_order`
//     直接返回 0（静默不动）。
//   - **5 月那届**（与大师赛同一窗口）：**只有 CN 赛区**改口径 —— 东区容器里的
//     CN 席位（`team_is_cn`，region 1/5）按**刚打完的春季统一季后赛名次** 1-12
//     （排除本届大师赛参赛队）重排；KR 席位与整个西区容器**保持引擎原生**，
//     一个都不动。
//   - **11/12 月那届**（秋季，排在资格赛之后）：全容器按**年总积分榜**重排；
//     东区取东区（region 0/1/5）且不在本届年总 16 队里的队，西区取西区
//     （region 2/3/4）且不在本届年总 16 队里的队，各取「本容器队数」那么多。
//
// ⚠️ 幂等键**每届各自一个**：旧代码用 `current_qual_tag()`（= 最老的资格赛
// tag），2026 年写了一次 `chall_fix_1355` 之后每年都命中它、直接 return，
// 从那以后一次都没生效。现在键里带上容器自己的赛季标识（最小 Match id），
// 与 `masters_season_tag` 同一思路。口径改了就 +1（"2"→"3"）：旧版写下的锁
// 不阻止新规则重新评估。
//
// ⚠️ 东/西**各自判断**：东区容器里 CN（region 1/5，含被 mod 征用的 region 5 B 组）
// 和 KR（region 0）混在一起；西区只有 region 2/3/4，没有 CN。
//
// ⚠️ 为什么不能复用 `maybe_write_final16` 的 `pair_cup_replacements`：
// 那个函数要求「旧队集合与新队集合元素个数完全相等、一一对应」（它在
// `stale.len() != missing.len()` 时直接返回 None）。引擎抽签塞的队和我们
// 想要的队通常**重叠几支**，差集大小不等 ⇒ 永远返回 None ⇒ 静默不动。
// 秋季改成「按索引直接覆盖」，只要两边大小相同就能写；5 月 CN 席位走
// `masters_cn_map` 那套「旧 CN 席位 ↔ 名次里补进来的队」等量映射。
pub(crate) const CHALLENGER_FIX_VER: &str = "3";
pub(crate) const CHALLENGER_FIX_PREFIX: &str = "chall_fix_";

/// 年总名单最多能「向前供」多少天：从资格赛定稿到同届杯赛淘汰赛结束。
///
/// `SeasonTail` 从资格赛结束到年总淘汰赛结束约 45~60 天，90 天足够覆盖任何
/// 排期；而下一届 5 月杯赛距上一个 11 月的资格赛约 160 天，落在窗口外。
pub(crate) const CHALLENGER_ANNUAL_WINDOW_DAYS: i64 = 90;

/// 某一届挑战者杯该排除的「本届年总 16 队」。
///
/// `Some(v)` = 用 v 作排除名单；`None` = 这届无法用年总口径。
///
/// 判据两条，缺一不可：
///   ① **先后**：名单 `qual_teams_{tag}` 在资格赛结束后才写出，杯赛必须排在它之后；
///   ② **窗口**：必须是不久之后（`CHALLENGER_ANNUAL_WINDOW_DAYS`）。
///      只判先后是不够的 —— 2026-11 的资格赛同样「早于」2027-05 的杯赛，
///      但那是**上一届**的名单，拿它排除会把今年的强队错挡在门外。
///
/// 早于资格赛的届（5 月那届）→ `None`，由调用方改用大师赛名次。
///
/// 纯函数，便于单测：`qual_final_day` 是名单对应的资格赛末日。
pub(crate) fn challenger_exclusion_by_date(
    cup_first_day: &str,
    qual_final_day: Option<&str>,
    qual_teams: Option<&[usize]>,
) -> Option<Vec<usize>> {
    let (final_day, teams) = (qual_final_day?, qual_teams?);
    if teams.len() != FINAL_TEAMS {
        return None;
    }
    if final_day.is_empty() || cup_first_day.is_empty() {
        return None;
    }
    // ① 杯赛必须排在名单定稿之后。
    if cup_first_day < final_day {
        return None;
    }
    // ② 且不能隔太久（否则那是上一届的名单）。
    let latest = shift_day(final_day, CHALLENGER_ANNUAL_WINDOW_DAYS);
    if cup_first_day > latest.as_str() {
        return None;
    }
    Some(teams.to_vec())
}

/// 5 月那届 CN 赛区的候选：春季统一季后赛名次里**没进本届大师赛**的队（保序）。
///
/// 同一支队不该同时出现在大师赛和挑战者杯里；引擎原生也按「大师赛取前 4、
/// 挑战者杯取后面」来分开，这里只是把 CN 那段换成春季季后赛的官方名次。
pub(crate) fn challenger_cn_pool(rank: &[usize], masters_teams: &[usize]) -> Vec<usize> {
    let in_masters: HashSet<usize> = masters_teams.iter().copied().collect();
    rank.iter()
        .copied()
        .filter(|t| !in_masters.contains(t))
        .collect()
}

/// 按 Tournament 名取**本次**（日期在夏季总决赛之后）的容器 id。
///
/// 不能直接用 `Tournament.competitions` 的全部 id：那里同时挂着春季那届。
#[allow(dead_code)]
pub(crate) fn tournament_comps_after(
    ctx: &StableServerCtx<'_>,
    name: &str,
    summer_final: &str,
) -> Vec<usize> {
    let mut out = Vec::new();
    for tid in ctx.record_ids(RecordKindV1::Tournament) {
        if ctx
            .record_get_string(RecordKindV1::Tournament, tid, "name")
            .as_deref()
            != Some(name)
        {
            continue;
        }
        let Some(cj) = ctx.record_get_json(RecordKindV1::Tournament, tid, "competitions") else {
            continue;
        };
        for cid in parse_ids(&cj) {
            let mut earliest: Option<String> = None;
            for field in ["group_matches", "tournament_matches"] {
                let Some(mj) =
                    ctx.record_get_json(RecordKindV1::TournamentCompetition, cid, field)
                else {
                    continue;
                };
                for mid in parse_ids(&mj) {
                    let d = match_date(ctx, mid);
                    if d.len() >= 10 {
                        let day = d[..10].to_string();
                        if earliest.as_ref().map_or(true, |e| day < *e) {
                            earliest = Some(day);
                        }
                    }
                }
            }
            let Some(earliest) = earliest else { continue };
            if earliest.as_str() > summer_final.get(..10).unwrap_or("") {
                out.push(cid);
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// 容器当前的 `team_seeds` 是不是**恰好**就是目标名单（同集合即可，不看顺序）。
///
/// `swap_slots_in_order` 返回 0 有两种含义，必须分开：① 已经是目标名单（该落键
/// 收工）；② 席位队数与目标不等（还没抽签 / 抽签数量异常，绝不能落键）。这个
/// 谓词只区分 ①。
pub(crate) fn container_already_has(ctx: &StableServerCtx<'_>, cid: usize, want: &[usize]) -> bool {
    let Some(j) = ctx.record_get_json(RecordKindV1::TournamentCompetition, cid, "team_seeds")
    else {
        return false;
    };
    let cur = json_num_keys(&j);
    if cur.len() != want.len() {
        return false;
    }
    let a: HashSet<usize> = cur.into_iter().collect();
    let b: HashSet<usize> = want.iter().copied().collect();
    a == b
}

/// 按索引直接覆盖 `team_seeds` / `groups` / `statistics` 的队 id（保序）。
///
/// 与 `pair_cup_replacements` 的区别：那个要求「旧集合↔新集合」是**等量替换**，
/// 差集不等就返回 None（引擎抽签有几支重合时必然不等）。这里直接按
/// 「容器当前有 n 支队，就把它们依次换成 new[0..n]」写，允许重合队原地不动。
pub(crate) fn swap_slots_in_order(
    ctx: &mut StableServerCtx<'_>,
    cid: usize,
    want: &[usize],
    gms: &[usize],
    tms: &[usize],
) -> usize {
    let Some(seeds) =
        ctx.record_get_json(RecordKindV1::TournamentCompetition, cid, "team_seeds")
    else {
        return 0;
    };
    let cur = json_num_keys(&seeds);
    if cur.len() != want.len() {
        return 0; // 队数对不上：宁可不动，也不写半套
    }
    let map: Vec<(usize, usize)> = cur
        .iter()
        .copied()
        .zip(want.iter().copied())
        .filter(|(a, b)| a != b)
        .collect();
    if map.is_empty() {
        return 0; // 已经是想要的那套
    }
    for (field, min_depth) in [
        ("team_seeds", 1usize),
        ("groups", 1usize),
        ("statistics", 1usize),
    ] {
        let Some(old) = ctx.record_get_json(RecordKindV1::TournamentCompetition, cid, field) else {
            continue;
        };
        let new = json_swap_keys(&old, &map, min_depth);
        if new != old {
            rec_set_json(ctx, RecordKindV1::TournamentCompetition, cid, field, &new);
        }
    }
    for &m in gms.iter().chain(tms.iter()) {
        for field in ["team1", "team2"] {
            let Some(old) = ctx.record_get_json(RecordKindV1::Match, m, field) else {
                continue;
            };
            let new = json_swap_teams(&old, &map);
            if new != old {
                match_set_side_json(ctx, m, field, &new);
            }
        }
    }
    map.len()
}

/// 球队所属联赛的 region_id（0 韩 / 1 中 / 2 欧 / 3 / 4 / 5 日）。
///
/// Team 记录本身没有 region 字段（实测只读到 `league_id` / `name` / `logo`），
/// 所以走 Team.league_id → League.region_id 这条链。
pub(crate) fn team_region(ctx: &StableServerCtx<'_>, t: usize) -> Option<i64> {
    let lid = team_league(ctx, t)?;
    league_region(ctx, lid)
}

/// 挑战者杯东/西的赛区划分，与引擎原生一致：
/// E = region 0(韩)/1(中)/5(日)，W = region 2(欧)/3/4。纯函数，便于单测。
pub(crate) fn region_is_east(r: i64) -> bool {
    r == 0 || r == 1 || r == 5
}
pub(crate) fn region_is_west(r: i64) -> bool {
    r == 2 || r == 3 || r == 4
}

/// 秋季挑战者杯（`Pool::Annual`）候选池不足 `limit` 时的同半球兜底补齐：
/// 年总积分榜不含 K甲（`TACJ2`）且低分队可能缺席，扣除年总 16 强后东区可能不足 16 队。
/// 此处按「剩余真 KPL 队 → K甲 排名队 → 同半球其它一级联赛队」顺序补足，排除 `final16` 与挂名队。
pub(crate) fn extend_challenger_fallback(
    ctx: &StableServerCtx<'_>,
    want: &mut Vec<usize>,
    final16: &[usize],
    east: bool,
    limit: usize,
) {
    if want.len() >= limit {
        return;
    }
    let in_final: HashSet<usize> = final16.iter().copied().collect();
    let fillers: HashSet<usize> = filler_ids(ctx).into_iter().collect();
    let mut try_push = |t: usize| {
        if want.len() < limit
            && !in_final.contains(&t)
            && !fillers.contains(&t)
            && !want.contains(&t)
        {
            want.push(t);
        }
    };
    if east {
        for t in all_real_kpl_team_ids(ctx) {
            try_push(t);
        }
        for t in kgl_fallback_teams(ctx) {
            try_push(t);
        }
    }
    let mut d0_lids: HashSet<usize> = HashSet::new();
    for lid in ctx.record_ids(RecordKindV1::League) {
        let div_ok = ctx
            .record_get_json(RecordKindV1::League, lid, "division")
            .and_then(|s| s.trim().parse::<i64>().ok())
            == Some(0);
        let reg_ok = league_region(ctx, lid).map_or(false, |r| {
            if east {
                region_is_east(r)
            } else {
                region_is_west(r)
            }
        });
        if div_ok && reg_ok {
            d0_lids.insert(lid);
        }
    }
    let mut extra: Vec<usize> = ctx
        .record_ids(RecordKindV1::Team)
        .into_iter()
        .filter(|&t| team_league(ctx, t).map_or(false, |l| d0_lids.contains(&l)))
        .collect();
    extra.sort_unstable();
    for t in extra {
        try_push(t);
    }
}

/// 纯逻辑：检测 0.8.0 瑞士轮杯赛的「跨区重复队坍缩为 15 队」异常（Mode 2）。
///
/// 触发机理：引擎 `0x1b9cde0` 拼出 16 项 `entries`（含 1 支同时出现在 `TACC` 与 `TACJ2` 的重复队），
/// 插入 `team_seeds`/`groups[0]` 两个 `HashMap` 时同 key 覆盖 → 坍缩成 15 队，而 R1 仍生成 8 场
/// （该重复队在 R1 出现 2 次，其余 14 队各 1 次），随后的 R2（`0x1b9a560`）因奇数战绩桶直接瘫痪。
///
/// 命中全部严格前置条件时返回 `Some((dup_tid, second_mid, second_side /* 1 or 2 */, next_seed))`。
pub(crate) fn detect_swiss_dup15(
    seeds_json: &str,
    groups_json: &str,
    match_sides: &[(usize, usize, usize)],
) -> Option<(usize, usize, usize, i64)> {
    if match_sides.len() != 8 {
        return None;
    }
    let Some(JVal::Obj(seed_entries)) = jval_parse(seeds_json) else {
        return None;
    };
    if seed_entries.len() != 15 {
        return None;
    }
    let mut seed_set: HashSet<usize> = HashSet::with_capacity(15);
    let mut max_seed: i64 = 0;
    for (k, v) in &seed_entries {
        let tid = k.parse::<usize>().ok()?;
        if !seed_set.insert(tid) {
            return None;
        }
        if let Some(sv) = v.as_i64() {
            max_seed = max_seed.max(sv);
        }
    }
    let Some(JVal::Arr(groups)) = jval_parse(groups_json) else {
        return None;
    };
    if groups.len() != 1 {
        return None;
    }
    let JVal::Obj(ref g_entries) = groups[0] else {
        return None;
    };
    if g_entries.len() != 15 {
        return None;
    }
    let mut g_set: HashSet<usize> = HashSet::with_capacity(15);
    for (k, _) in g_entries {
        let tid = k.parse::<usize>().ok()?;
        g_set.insert(tid);
    }
    if g_set != seed_set {
        return None;
    }

    let mut counts: HashMap<usize, usize> = HashMap::with_capacity(15);
    let mut second_occ: Option<(usize, usize, usize)> = None;
    for &(mid, t1, t2) in match_sides {
        for (side, tid) in [(1usize, t1), (2usize, t2)] {
            if !seed_set.contains(&tid) {
                return None;
            }
            let c = counts.entry(tid).or_insert(0);
            *c += 1;
            if *c == 2 {
                if second_occ.is_some() {
                    return None; // 多于 1 个重复队，不盲修
                }
                second_occ = Some((tid, mid, side));
            } else if *c > 2 {
                return None;
            }
        }
    }
    if counts.len() != 15 {
        return None;
    }
    let (dup_tid, second_mid, second_side) = second_occ?;
    Some((dup_tid, second_mid, second_side, (max_seed + 1).max(16)))
}

/// 纯逻辑：向 `team_seeds` JSON 对象插入新队种子（按数字键升序排列）。
pub(crate) fn insert_seed_entry(seeds_json: &str, new_tid: usize, seed: i64) -> Option<String> {
    let JVal::Obj(mut entries) = jval_parse(seeds_json)? else {
        return None;
    };
    let key = new_tid.to_string();
    if entries.iter().any(|(k, _)| k == &key) {
        return None;
    }
    entries.push((key, JVal::Int(seed)));
    entries.sort_by(|a, b| {
        let ka = a.0.parse::<usize>().ok();
        let kb = b.0.parse::<usize>().ok();
        match (ka, kb) {
            (Some(x), Some(y)) => x.cmp(&y),
            _ => a.0.cmp(&b.0),
        }
    });
    Some(jval_to_string(&JVal::Obj(entries)))
}

/// 纯逻辑：向未开打的 0.8.0 单组瑞士轮 `groups` JSON（`[{...}]`）补入第 16 支队，
/// 直接克隆现有未开打条目的精确数据结构，保证与引擎 serde schema 100% 一致。
pub(crate) fn insert_swiss_group_entry(groups_json: &str, new_tid: usize) -> Option<String> {
    let JVal::Arr(mut groups) = jval_parse(groups_json)? else {
        return None;
    };
    if groups.len() != 1 {
        return None;
    }
    let JVal::Obj(ref mut entries) = groups[0] else {
        return None;
    };
    let key = new_tid.to_string();
    if entries.is_empty() || entries.iter().any(|(k, _)| k == &key) {
        return None;
    }
    let template = entries[0].1.clone();
    entries.push((key, template));
    entries.sort_by(|a, b| {
        let ka = a.0.parse::<usize>().ok();
        let kb = b.0.parse::<usize>().ok();
        match (ka, kb) {
            (Some(x), Some(y)) => x.cmp(&y),
            _ => a.0.cmp(&b.0),
        }
    });
    Some(jval_to_string(&JVal::Arr(groups)))
}

/// 赛前自愈：若未开打的挑战者杯容器处于「跨区重队坍缩为 15 队（R1 8 场含 1 支重复队）」状态，
/// 自动将重复队的第 2 次出场替换为同半球未参赛候补队，并补齐 `team_seeds` 与 `groups[0]` 到 16 队，
/// 使瑞士轮第 2–5 轮（`0x1b9a560`）恢复正常偶数配对。
pub(crate) fn heal_swiss_dup_15_to_16(
    ctx: &mut StableServerCtx<'_>,
    cid: usize,
    east: bool,
    first_day: &str,
    gms: &[usize],
    tms: &[usize],
) -> Option<(usize, usize)> {
    if gms.len() != 8
        || gms
            .iter()
            .chain(tms.iter())
            .any(|&m| match_has_any_set(ctx, m))
    {
        return None;
    }
    let seeds_json = ctx.record_get_json(RecordKindV1::TournamentCompetition, cid, "team_seeds")?;
    let groups_json = ctx.record_get_json(RecordKindV1::TournamentCompetition, cid, "groups")?;
    let mut sides: Vec<(usize, usize, usize)> = Vec::with_capacity(8);
    for &mid in gms {
        let t1 = concrete_team(ctx, mid, "team1")?;
        let t2 = concrete_team(ctx, mid, "team2")?;
        sides.push((mid, t1, t2));
    }
    let (dup_tid, second_mid, second_side, next_seed) =
        detect_swiss_dup15(&seeds_json, &groups_json, &sides)?;

    // 收集已占用队（本容器 15 队 + 同窗口 Masters / Champions 参赛队）与挂名队
    let mut used: HashSet<usize> = json_num_keys(&seeds_json).into_iter().collect();
    for other_cid in masters_comps(ctx).into_iter().chain(champions_comps(ctx)) {
        let od = comp_first_day(ctx, other_cid);
        if cups_in_same_window(Some(first_day), od.as_deref()) {
            if let Some(ps) = masters_participants(ctx, other_cid) {
                used.extend(ps);
            }
        }
    }
    let fillers: HashSet<usize> = filler_ids(ctx).into_iter().collect();

    let mut cands: Vec<usize> = Vec::new();
    if east {
        if let Some((_, spring_rank)) = cn_spring_rank_before(ctx, first_day) {
            cands.extend(spring_rank);
        }
        cands.extend(all_real_kpl_team_ids(ctx));
        cands.extend(kgl_fallback_teams(ctx));
    }
    let excl: Vec<usize> = used.iter().copied().collect();
    let cand_limit = cands.len() + 4;
    extend_challenger_fallback(ctx, &mut cands, &excl, east, cand_limit);
    let new_tid = cands
        .into_iter()
        .find(|t| !used.contains(t) && !fillers.contains(t))?;

    let new_seeds = insert_seed_entry(&seeds_json, new_tid, next_seed)?;
    let new_groups = insert_swiss_group_entry(&groups_json, new_tid)?;
    let side_field = if second_side == 1 { "team1" } else { "team2" };
    if !match_set_side_json(ctx, second_mid, side_field, &format!("{{\"Normal\":{new_tid}}}")) {
        return None;
    }
    rec_set_json(ctx, RecordKindV1::TournamentCompetition, cid, "team_seeds", &new_seeds);
    rec_set_json(ctx, RecordKindV1::TournamentCompetition, cid, "groups", &new_groups);
    Some((dup_tid, new_tid))
}

/// 诊断用：统计容器 `team_seeds` 的队数与各赛区（`region_id`）席位分布，如 `16队[r0=6,r1=4,r5=6]`。
pub(crate) fn describe_cup_regions(ctx: &StableServerCtx<'_>, cid: usize) -> String {
    let cur = ctx
        .record_get_json(RecordKindV1::TournamentCompetition, cid, "team_seeds")
        .map(|j| json_num_keys(&j))
        .unwrap_or_default();
    let mut by_reg: HashMap<i64, usize> = HashMap::new();
    for &t in &cur {
        let r = team_region(ctx, t).unwrap_or(-1);
        *by_reg.entry(r).or_insert(0) += 1;
    }
    let mut pairs: Vec<(i64, usize)> = by_reg.into_iter().collect();
    pairs.sort_unstable_by_key(|(r, _)| *r);
    let parts: Vec<String> = pairs.into_iter().map(|(r, c)| format!("r{r}={c}")).collect();
    format!("{}队[{}]", cur.len(), parts.join(","))
}

/// 挑出挑战者杯的候选队（**纯逻辑**，可直接单测）。
///
/// 输入是已按积分降序排好的年总积分榜；按顺序取「不在年总 16 队、且赛区匹配」
/// 的前 `limit` 队。
///
/// `regions` 是预先算好的「team id → region」：**不能**在这里逐队去读
/// `League.region_id`（跨赛区积分榜有几十支队，一个个查就是几十次 FFI）。
/// 缺少 region 的队按「不匹配」处理——宁可不选，也不要猜错赛区。
pub(crate) fn challenger_pool(
    table: &[AnnualRow],
    final16: &[usize],
    regions: &HashMap<usize, i64>,
    east: bool,
    limit: usize,
) -> Vec<usize> {
    let in_final: HashSet<usize> = final16.iter().copied().collect();
    let want_region = |r: i64| if east { region_is_east(r) } else { region_is_west(r) };
    table
        .iter()
        .map(|r| r.team)
        .filter(|t| !in_final.contains(t))
        .filter(|t| regions.get(t).copied().map_or(false, want_region))
        .take(limit)
        .collect()
}

/// 给一批队算「team → region」，供 `challenger_pool*` 做东/西切分。
///
/// 逐队走 Team → League 链是 FFI，调用方只传真正需要的队（年总榜或某届名次），
/// 不要传全库。
pub(crate) fn regions_of(ctx: &StableServerCtx<'_>, teams: &[usize]) -> HashMap<usize, i64> {
    let mut out = HashMap::new();
    for &t in teams {
        if let Some(reg) = team_region(ctx, t) {
            out.insert(t, reg);
        }
    }
    out
}

/// 挑战者杯选队：队数跟着容器实际的 `team_seeds` 走；按届分两套口径。
///
///   - 11/12 月那届（排在资格赛之后）：整容器按年总积分榜重排 —— 东区 region
///     0/1/5、西区 region 2/3/4，各排除本届年总 16 队后取「本容器队数」那么多。
///   - 5 月那届（与大师赛同窗口）：**只有 CN 赛区**按刚打完的春季统一季后赛名次
///     重排（东区容器里的 CN 席位，排除本届大师赛参赛队）；KR 与西区保持引擎原生。
///
/// 性能：年总榜实测 178ms，只有「确实有杯赛要改、且这届走年总口径」时才该算。
/// 先做廉价预筛（幂等键 + 是否已开打），没有待办直接返回；年总榜按需惰性构建。
/// 跨 tick 短路：所有挑战者杯容器都已有收工键且 TournamentCompetition id 集合
/// 没变时直接返回（新容器 / 换季会让 id 集合变化自动失效）。
pub(crate) fn maybe_write_challengers(ctx: &mut StableServerCtx<'_>) {
    if !WRITE_CHALLENGERS {
        return;
    }
    let east_cids = tournament_comps_named(ctx, "Challengers E");
    let west_cids = tournament_comps_named(ctx, "Challengers W");
    let mut chall_cids: Vec<usize> = east_cids.iter().chain(west_cids.iter()).copied().collect();
    chall_cids.sort_unstable();
    chall_cids.dedup();
    if chall_cids.is_empty() {
        return;
    }
    if let Some(done_ids) = lock_played().challengers_done.clone() {
        if done_ids == chall_cids {
            return;
        }
    }
    let mut lines: Vec<String> = Vec::new();
    let mut done = 0usize;
    let mut skipped = 0usize;
    let mut keyed = 0usize;
    let mut all_locked = true;

    struct Todo {
        name: &'static str,
        east: bool,
        cid: usize,
        /// 容器自己的首场 Match id —— 每届的幂等键。
        tag: usize,
        first_day: String,
        gms: Vec<usize>,
        tms: Vec<usize>,
        /// 容器当前的实际队数（`team_seeds` 的键数）：不写死。
        n_slots: usize,
    }
    let mut todo: Vec<Todo> = Vec::new();

    // 候选容器：所有挑战者杯东/西容器，逐个按它**自己的**日期分类处理。
    for (name, east, cids) in [
        ("Challengers E", true, &east_cids),
        ("Challengers W", false, &west_cids),
    ] {
        for &cid in cids {
            // 每届一个幂等键：容器自己的比赛 id 最小值（每季新分配，天然唯一）。
            let Some(tag) = masters_season_tag(ctx, cid) else {
                all_locked = false; // 还没抽签/没比赛：不能设短路缓存
                continue;
            };
            let key = format!("{CHALLENGER_FIX_PREFIX}{tag}");
            if ctx.save_get_string(&key).as_deref() == Some(CHALLENGER_FIX_VER) {
                keyed += 1;
                continue;
            }
            let gms = ctx
                .record_get_json(RecordKindV1::TournamentCompetition, cid, "group_matches")
                .map(|j| parse_ids(&j))
                .unwrap_or_default();
            let tms = ctx
                .record_get_json(
                    RecordKindV1::TournamentCompetition,
                    cid,
                    "tournament_matches",
                )
                .map(|j| parse_ids(&j))
                .unwrap_or_default();
            let fin = ctx
                .record_get_json(RecordKindV1::TournamentCompetition, cid, "finalized")
                .as_deref()
                == Some("true");
            // 已开打 / 已 finalize 的容器绝不改（会篡改战绩）。这是唯一该落键的跳过。
            if fin || gms.iter().chain(tms.iter()).any(|&m| is_played(ctx, m)) {
                skipped += 1;
                lines.push(format!("{name}/cid{cid}: 已开打⇒不动"));
                ctx.save_set_string(&key, CHALLENGER_FIX_VER);
                continue;
            }
            // 开赛日只对「真要改」的容器算（要逐场读日期，别为历史届白付）。
            let Some(first_day) = gms
                .iter()
                .chain(tms.iter())
                .map(|&m| match_date(ctx, m))
                .filter(|d| d.len() >= 10)
                .map(|d| d[..10].to_string())
                .min()
            else {
                all_locked = false;
                continue;
            };
            // 容器实际队数（用户 2026-12-18：「游戏本身东部有几个队就按几个队来」）。
            let mut n_slots = ctx
                .record_get_json(RecordKindV1::TournamentCompetition, cid, "team_seeds")
                .map(|j| json_num_keys(&j).len())
                .unwrap_or(0);
            if n_slots == 0 {
                all_locked = false;
                lines.push(format!("{name}/cid{cid}: team_seeds 还没写"));
                continue;
            }
            // Mode-2 赛前自愈：若因跨区重队导致 16 队瑞士轮坍缩为 15 队，立刻补回第 16 队再走正常重排。
            if n_slots == 15 {
                if let Some((dup_tid, new_tid)) =
                    heal_swiss_dup_15_to_16(ctx, cid, east, &first_day, &gms, &tms)
                {
                    done += 1;
                    n_slots = 16;
                    all_locked = false;
                    lines.push(format!(
                        "{name}/cid{cid}: 自愈瑞士轮重队坍缩 15→16（dup={dup_tid} 补={new_tid}）"
                    ));
                }
            }
            todo.push(Todo {
                name,
                east,
                cid,
                tag,
                first_day,
                gms,
                tms,
                n_slots,
            });
        }
    }
    if todo.is_empty() {
        if keyed > 0 || skipped > 0 {
            ctx.save_set_string(
                "kpl_diag_chall",
                &format!(
                    "改了0个容器 已锁定{keyed} 本次锁定{skipped} | {}",
                    lines.join("; ")
                ),
            );
        }
        if all_locked {
            lock_played().challengers_done = Some(chall_cids);
        }
        return;
    }

    // 年总榜惰性构建：只有走 `Pool::Annual` 的届才付这 178ms。
    let mut table: Option<Vec<AnnualRow>> = None;
    let mut table_regions: Option<HashMap<usize, i64>> = None;

    for w in &todo {
        let key = format!("{CHALLENGER_FIX_PREFIX}{}", w.tag);
        match challenger_pool_for(ctx, &w.first_day) {
            Pool::NotYet { why } => {
                // 还读不到任何名单 ⇒ 下个 tick 再来（**不落键**）。
                all_locked = false;
                lines.push(format!("{}/cid{}: {why}⇒等", w.name, w.cid));
            }
            Pool::Annual(final16) => {
                if table.is_none() {
                    let mut trace = String::new();
                    table = Some(annual_table(ctx, &mut trace));
                }
                let t = table.as_deref().unwrap_or(&[]);
                let regs = table_regions.get_or_insert_with(|| {
                    regions_of(ctx, &t.iter().map(|r| r.team).collect::<Vec<_>>())
                });
                let mut want = challenger_pool(t, &final16, regs, w.east, w.n_slots);
                if want.len() < w.n_slots {
                    extend_challenger_fallback(ctx, &mut want, &final16, w.east, w.n_slots);
                }
                if want.len() < w.n_slots {
                    // 池子不够「本容器队数」⇒ 这一侧不动（宁缺勿滥，写半套会让赛程崩）。
                    all_locked = false;
                    lines.push(format!(
                        "{}/cid{}({}): 可选队只有 {} 队，不足 {} ⇒ 跳过",
                        w.name,
                        w.cid,
                        describe_cup_regions(ctx, w.cid),
                        want.len(),
                        w.n_slots
                    ));
                    continue;
                }
                let n = swap_slots_in_order(ctx, w.cid, &want, &w.gms, &w.tms);
                if n > 0 {
                    done += 1;
                    all_locked = false; // 下个 tick 复查（可能被引擎开赛时重播种）
                    lines.push(format!(
                        "{}/cid{}({}): 换 {n} 队（年总积分榜）",
                        w.name,
                        w.cid,
                        describe_cup_regions(ctx, w.cid)
                    ));
                } else if container_already_has(ctx, w.cid, &want) {
                    // 已经是目标名单 ⇒ 落键收工，别再每帧重算一遍池子。
                    // 只有「确实已经是目标」才落键：容器还没抽签时 `swap_slots_in_order`
                    // 同样返回 0，那不是「已就位」，落键会把一届永久跳过。
                    lines.push(format!(
                        "{}/cid{}({}): 已是目标名单",
                        w.name,
                        w.cid,
                        describe_cup_regions(ctx, w.cid)
                    ));
                    ctx.save_set_string(&key, CHALLENGER_FIX_VER);
                } else {
                    all_locked = false;
                    lines.push(format!(
                        "{}/cid{}({}): 席位与目标名单队数不符⇒不动",
                        w.name,
                        w.cid,
                        describe_cup_regions(ctx, w.cid)
                    ));
                }
            }
            Pool::SpringCn { rank, masters_teams } => {
                if !w.east {
                    // 5 月那届只有 CN 赛区改口径；西区（EU/NA/SA）保持引擎原生。
                    lines.push(format!(
                        "{}/cid{}({}): 5月西区按引擎原生⇒不动",
                        w.name,
                        w.cid,
                        describe_cup_regions(ctx, w.cid)
                    ));
                    ctx.save_set_string(&key, CHALLENGER_FIX_VER);
                    continue;
                }
                // 东区容器：只换 CN 席位（KR 席位保持引擎原生）。
                let cands = challenger_cn_pool(&rank, &masters_teams);
                match write_masters_cn_slots(ctx, w.cid, &cands) {
                    MastersFix::Wrote(n) => {
                        done += 1;
                        all_locked = false; // 开打前每个 tick 复查（引擎可能重播种）
                        lines.push(format!(
                            "{}/cid{}({}): 换 {n} 个 CN 席位（春季季后赛名次）",
                            w.name,
                            w.cid,
                            describe_cup_regions(ctx, w.cid)
                        ));
                    }
                    MastersFix::AlreadyOk => {
                        all_locked = false;
                        lines.push(format!(
                            "{}/cid{}({}): CN 席位已是春季季后赛名次（待开打复查）",
                            w.name,
                            w.cid,
                            describe_cup_regions(ctx, w.cid)
                        ));
                    }
                    MastersFix::NotDrawn => {
                        all_locked = false;
                        lines.push(format!("{}/cid{}: team_seeds 还没写", w.name, w.cid));
                    }
                    MastersFix::Mismatch => {
                        all_locked = false;
                        lines.push(format!(
                            "{}/cid{}({}): CN 席位/春季名次对不上⇒等下个 tick",
                            w.name,
                            w.cid,
                            describe_cup_regions(ctx, w.cid)
                        ));
                    }
                    MastersFix::Locked => {
                        lines.push(format!(
                            "{}/cid{}({}): 已开打⇒不动",
                            w.name,
                            w.cid,
                            describe_cup_regions(ctx, w.cid)
                        ));
                        ctx.save_set_string(&key, CHALLENGER_FIX_VER);
                    }
                }
            }
        }
    }
    save_diag_if_changed(
        ctx,
        "kpl_diag_chall",
        &format!(
            "改了{done}个容器 已锁定{keyed} 本次锁定{skipped} | {}",
            lines.join("; ")
        ),
    );
    if all_locked {
        lock_played().challengers_done = Some(chall_cids);
    }
}

pub(crate) const WRITE_CHALLENGERS: bool = true;

/// 某一届挑战者杯该用哪套名单（见 `challenger_pool_for` 的按日期分流）。
pub(crate) enum Pool {
    /// 11/12 月那届：排除本届年总 16 队，池子 = 年总积分榜。
    Annual(Vec<usize>),
    /// 5 月那届：只改 CN 赛区 —— 春季统一季后赛名次 1-12（含 11-12 名 A5/A6），
    /// 另给本届大师赛参赛队名单供排除。KR/西区保持引擎原生不碰。
    SpringCn { rank: Vec<usize>, masters_teams: Vec<usize> },
    /// 两套都还读不到。
    NotYet { why: String },
}

/// 按杯赛开赛日决定这一届用哪套名单。
///
/// 刻意不接年总榜参数：5 月口径用的是春季季后赛名次，与年总积分榜无关。
/// 让这个判定依赖年总榜就等于「每帧都要先算 178ms 的年总榜」。
pub(crate) fn challenger_pool_for(ctx: &StableServerCtx<'_>, cup_first_day: &str) -> Pool {
    // ① 秋季口径：开赛日晚于某届资格赛末日（且在其后 90 天内）⇒ 用那届的年总 16 队。
    for tag in existing_qual_tags(ctx) {
        let Some(qual_final_day) = qual_final_day(ctx, tag) else {
            continue;
        };
        let teams = save_id_list(ctx, &format!("{QUAL_SLOT_PREFIX}teams_{}", tag));
        if let Some(excl) =
            challenger_exclusion_by_date(cup_first_day, Some(&qual_final_day), teams.as_deref())
        {
            return Pool::Annual(excl);
        }
    }

    // 若是秋季挑战者杯（9 月及之后开赛，或晚于同年夏季总决赛），绝不跌落到 5 月春季分支。
    let month: u32 = cup_first_day
        .get(5..7)
        .and_then(|m| m.parse().ok())
        .unwrap_or(0);
    if month >= 9 {
        return Pool::NotYet {
            why: format!("{cup_first_day} 秋季挑战者杯等待资格赛定稿"),
        };
    }

    // ② 5 月那届（排在所有资格赛之前）：CN 赛区按刚打完的春季统一季后赛名次。
    //    仍需本届大师赛参赛队名单：进了大师赛的 CN 队不再打挑战者杯。
    let Some(masters_cid) = masters_comp_for_day(ctx, cup_first_day) else {
        return Pool::NotYet {
            why: format!("{cup_first_day} 那届大师赛容器读不到"),
        };
    };
    let Some(masters_teams) = masters_participants(ctx, masters_cid) else {
        return Pool::NotYet {
            why: format!("大师赛 cid{masters_cid} 的参赛队读不到"),
        };
    };
    let Some((_source, rank)) = cn_spring_rank_before(ctx, cup_first_day) else {
        return Pool::NotYet {
            why: format!("{cup_first_day} 之前的春季统一季后赛名次读不到"),
        };
    };
    Pool::SpringCn {
        rank,
        masters_teams,
    }
}

/// 某届大师赛容器的参赛队（`team_seeds` 的键）。
pub(crate) fn masters_participants(ctx: &StableServerCtx<'_>, cid: usize) -> Option<Vec<usize>> {
    let j = ctx.record_get_json(RecordKindV1::TournamentCompetition, cid, "team_seeds")?;
    let v = json_num_keys(&j);
    (!v.is_empty()).then_some(v)
}

/// 与 `cup_first_day` **同期**的那届大师赛容器：开赛日之差不超 60 天、且不早于
/// 杯赛开赛日太远（大师赛与挑战者杯同窗口，前后差几天到几周）。
pub(crate) fn masters_comp_for_day(ctx: &StableServerCtx<'_>, cup_first_day: &str) -> Option<usize> {
    let mut best: Option<(String, usize)> = None;
    for cid in masters_comps(ctx) {
        let Some(d) = comp_first_day(ctx, cid) else {
            continue;
        };
        // 用「谁更接近」挑：两届同窗口时日期差很小，跨年时差一年。
        let nearby = d.as_str() >= shift_day(cup_first_day, -MASTERS_RANK_WINDOW_DAYS).as_str()
            && d.as_str() <= shift_day(cup_first_day, MASTERS_RANK_WINDOW_DAYS).as_str();
        if !nearby {
            continue;
        }
        if best.as_ref().map_or(true, |(bd, _)| d < *bd) {
            best = Some((d, cid));
        }
    }
    best.map(|(_, cid)| cid)
}

/// 某届资格赛的末日（`qual_day_{tag}` + 擂台赛/BO1 长度）。
///
/// 直接用落盘的起始日 + `SeasonTail` 口径推：资格赛固定 `TAIL_QUAL_DAYS` 天，
/// BO1 最坏 `TAIL_BO1_DAYS` 天，两者之后才是年总名单能定稿的最早时刻。
pub(crate) fn qual_final_day(ctx: &StableServerCtx<'_>, tag: usize) -> Option<String> {
    let start = ctx.save_get_string(&format!("{QUAL_SLOT_PREFIX}day_{}", tag))?;
    if start.len() < 10 {
        return None;
    }
    // 只有真正定稿写了名单的赛季才算「它产出了年总 16 队」。
    if ctx
        .save_get_string(&format!("{QUAL_SLOT_PREFIX}teams_{}", tag))
        .is_none()
    {
        return None;
    }
    Some(shift_day(
        &start[..10],
        TAIL_QUAL_DAYS + TAIL_GAP_AFTER_BO1 + TAIL_BO1_DAYS,
    ))
}

/// 按 Tournament 名取**全部**容器 id（不分届）。
pub(crate) fn tournament_comps_named(ctx: &StableServerCtx<'_>, name: &str) -> Vec<usize> {
    let mut out = Vec::new();
    for tid in ctx.record_ids(RecordKindV1::Tournament) {
        if ctx
            .record_get_string(RecordKindV1::Tournament, tid, "name")
            .as_deref()
            != Some(name)
        {
            continue;
        }
        let Some(cj) = ctx.record_get_json(RecordKindV1::Tournament, tid, "competitions") else {
            continue;
        };
        out.extend(parse_ids(&cj));
    }
    out.sort_unstable();
    out.dedup();
    out
}

// ======================== 大师赛（世界挑战者杯）CN 席位修正 ========================
//
// 为什么需要：引擎的国际杯种子表按**联赛常规赛名次**取队，每个赛区 4 席
// （见 `maybe_fix_cup_allocation` 顶部说明）。本 mod 把 region 5 征用成了 KPL 的
// **B 组**（TACJ），于是引擎眼里的「CN 赛区前 4」实际是「B 组前 4 —— 而且是按
// 联赛常规赛名次，不是统一季后赛名次」。后果实测（2026-12-03 存档）：
// 统一季后赛冠军杭州LGD.NBW 不在大师赛名单里，进去的是 B 组球队。
//
// 原来靠 `maybe_fix_cup_allocation` 从 region 5 剥名额兜底，但那张表在 world
// 里的偏移是**逐版本反汇编**得到的（`SEED_OFFS` 只有 0.6.5 与 0.7.0_beta2），
// 游戏更新到 0.8.0 后 `locate_seed_table` 返回 None，归一化整段失效
// （存档诊断键 `kpl_diag_seed = locate=none`，日志 `fix_cup_alloc=0` 141 帧）。
// 所以这里改走稳定 API 的记录接口：**抽签建好容器、但一场都还没打时**，
// 把容器里的 CN 席位换成官方最终名次的前 n 队。不碰内存，不依赖 tag，
// 也不依赖资格赛定稿（挑战者杯 `maybe_write_challengers` 就是因为等
// `qual_teams_{tag}` 而永远错过窗口，见存档 `kpl_diag_chall`）。
//
// 为什么只换 CN 席位：其它赛区引擎取的是对的（它们的 region 没被征用）。
// 只动 CN 才能把改动面压到最小，也不影响引擎自己的种子顺序与分组规则。
pub(crate) const FIX_MASTERS_CN: bool = true;
pub(crate) const MASTERS_FIX_VER: &str = "1";
pub(crate) const MASTERS_FIX_PREFIX: &str = "masters_fix_";
/// 新闻只推一次用（见 `maybe_fix_masters_cn` 顶部注释）。
pub(crate) const MASTERS_NOTICE_PREFIX: &str = "masters_notice_";

/// 一支队的赛区是不是 CN（region 1 = TACC/TACC2，region 5 = TACJ = B 组）。
///
/// 不能用 `is_cn_filler`（那只认挂名队）也不能靠队名（rename 之后认不出）：
/// Team → league_id → League.region_id 是存档里唯一的权威来源。
pub(crate) fn team_is_cn(ctx: &StableServerCtx<'_>, t: usize) -> bool {
    matches!(team_region(ctx, t), Some(1) | Some(5))
}

/// 纯逻辑：给定容器当前 CN 席位与官方最终名次，算出需要改名的 `(旧队, 新队)`。
///
/// 规则：CN 席位应坐「官方最终名次的前 n 名」（`rank` 就是统一季后赛 1-10 名）。
/// 已经在容器里的目标队跳过（否则写出重复队）；要腾出的席位 = 当前 CN 队里
/// 不属于前 n 名的那些。两个集合等大，所以能一一对应。
///
/// 任一侧数量对不上就返回 `None`（调用方整届不动）—— 宁可不动，也不要写半套。
pub(crate) fn masters_cn_map(cur: &[usize], cn_now: &[usize], rank: &[usize]) -> Option<Vec<(usize, usize)>> {
    let want: Vec<usize> = rank.iter().copied().take(cn_now.len()).collect();
    // 目标队已经在名单里（占的是别的席位）⇒ 不能再写一遍。
    let add: Vec<usize> = want.iter().copied().filter(|t| !cur.contains(t)).collect();
    let keep: Vec<usize> = cn_now.iter().copied().filter(|t| want.contains(t)).collect();
    // 要腾出的席位：当前 CN 队里不在「前 n 名」的。
    let drop: Vec<usize> = cn_now
        .iter()
        .copied()
        .filter(|t| !keep.contains(t))
        .collect();
    if drop.len() != add.len() {
        return None;
    }
    Some(drop.into_iter().zip(add).collect())
}

/// `write_masters_cn_slots` 的几种结局。
pub(crate) enum MastersFix {
    /// 真的改了 n 支队。
    Wrote(usize),
    /// 已经是官方名次，无需改。
    AlreadyOk,
    /// 还没抽签（无 `team_seeds`）。
    NotDrawn,
    /// 换队数量对不上（名次不足 / 席位异常）—— 整届不动，**不落幂等键**，
    /// 下个 tick 再来。绝不把它当成「已一致」：那会把错的名单永久锁死。
    Mismatch,
    /// 已开打 / 已 finalize —— 本季到此为止，别再试。
    Locked,
}

/// 这届大师赛是否已经不能改了（已开打或已 finalize）。
///
/// 抽出来单独判断有两个用处：① 写之前的安全闸；② 调用方可以**先**判死容器、
/// 再去算名次 —— 否则早年的已结束容器会永远卡在「等名次」上，诊断键也一直
/// 显示 pending，看起来像还有事没做完。
pub(crate) fn masters_container_locked(ctx: &StableServerCtx<'_>, cid: usize) -> bool {
    let fin = ctx
        .record_get_json(RecordKindV1::TournamentCompetition, cid, "finalized")
        .as_deref()
        == Some("true");
    if fin {
        return true;
    }
    ["group_matches", "tournament_matches"]
        .iter()
        .filter_map(|f| ctx.record_get_json(RecordKindV1::TournamentCompetition, cid, f))
        .flat_map(|j| parse_ids(&j))
        .any(|m| is_played(ctx, m))
}

/// 容器里最早一场非 2099 比赛的日期（`YYYY-MM-DD`）。没有比赛 = None。
pub(crate) fn comp_first_day(ctx: &StableServerCtx<'_>, cid: usize) -> Option<String> {
    ["group_matches", "tournament_matches"]
        .iter()
        .filter_map(|f| ctx.record_get_json(RecordKindV1::TournamentCompetition, cid, f))
        .flat_map(|j| parse_ids(&j))
        .map(|m| match_date(ctx, m))
        .filter_map(|d| (d.len() >= 10 && !d.starts_with("2099")).then(|| d[..10].to_string()))
        .min()
}

/// 把大师赛容器里的 CN 席位换成官方最终名次的前 n 队。
///
/// 安全闸：一场比赛都还没打、也没 finalize 才动 —— 已开打改名等于篡改战绩。
/// `rank` 由调用方按该容器的开赛日挑好（见 `final_rank_teams_before`）。
/// 调用方保证 `cid` 属于 "Masters" 这个 Tournament（见 `masters_comps`）。
pub(crate) fn write_masters_cn_slots(
    ctx: &mut StableServerCtx<'_>,
    cid: usize,
    rank: &[usize],
) -> MastersFix {
    let Some(seeds_json) =
        ctx.record_get_json(RecordKindV1::TournamentCompetition, cid, "team_seeds")
    else {
        return MastersFix::NotDrawn;
    };
    let cur = json_num_keys(&seeds_json);
    if cur.is_empty() {
        return MastersFix::NotDrawn;
    }
    let gms = ctx
        .record_get_json(RecordKindV1::TournamentCompetition, cid, "group_matches")
        .map(|j| parse_ids(&j))
        .unwrap_or_default();
    let tms = ctx
        .record_get_json(
            RecordKindV1::TournamentCompetition,
            cid,
            "tournament_matches",
        )
        .map(|j| parse_ids(&j))
        .unwrap_or_default();
    // 写之前的安全闸（调用方已先判过一次，这里再确保一次：本函数改的是战绩数据，
    // 宁可多查一遍，也不能在已开打的容器上动手）。
    if masters_container_locked(ctx, cid) {
        return MastersFix::Locked;
    }

    let cn_now: Vec<usize> = cur.iter().copied().filter(|&t| team_is_cn(ctx, t)).collect();
    if cn_now.is_empty() {
        // 一个 CN 席位都认不出来 ⇒ 赛区查询失败，不是「已一致」。绝不能被当成
        // 已修好去落键（那会把这份名单永久锁死）。
        return MastersFix::Mismatch;
    }
    let Some(map) = masters_cn_map(&cur, &cn_now, rank) else {
        // 数量对不上（见 `masters_cn_map` 的推导：差额 = 官方前 n 名里已经占着
        // 非 CN 席位的队数）。同样不能落键。
        return MastersFix::Mismatch;
    };
    if map.is_empty() {
        return MastersFix::AlreadyOk;
    }

    for (field, min_depth) in [
        ("team_seeds", 1usize),
        ("groups", 1usize),
        ("statistics", 1usize),
    ] {
        let Some(old) = ctx.record_get_json(RecordKindV1::TournamentCompetition, cid, field)
        else {
            continue;
        };
        let want_json = json_swap_keys(&old, &map, min_depth);
        if want_json != old {
            rec_set_json(ctx, RecordKindV1::TournamentCompetition, cid, field, &want_json);
        }
    }
    for &m in gms.iter().chain(tms.iter()) {
        for field in ["team1", "team2"] {
            let Some(old) = ctx.record_get_json(RecordKindV1::Match, m, field) else {
                continue;
            };
            let want_json = json_swap_teams(&old, &map);
            if want_json != old {
                match_set_side_json(ctx, m, field, &want_json);
            }
        }
    }
    MastersFix::Wrote(map.len())
}

/// 找 "Masters" 这个 Tournament 下的**全部**容器 id（含未抽签的空容器）。
///
/// 与 `find_masters_comp`（只返回已 finalize 的那个，给年度积分读名次用）互补：
/// 这里要的正是「还没打完」的容器。
pub(crate) fn masters_comps(ctx: &StableServerCtx<'_>) -> Vec<usize> {
    let cached = lock_played().masters_tids.clone();
    let tids = match cached {
        Some(v) => v,
        None => {
            let v: Vec<usize> = ctx
                .record_ids(RecordKindV1::Tournament)
                .into_iter()
                .filter(|&tid| {
                    ctx.record_get_string(RecordKindV1::Tournament, tid, "name")
                        .as_deref()
                        == Some("Masters")
                })
                .collect();
            lock_played().masters_tids = Some(v.clone());
            v
        }
    };
    let mut out = Vec::new();
    for tid in tids {
        let Some(cj) = ctx.record_get_json(RecordKindV1::Tournament, tid, "competitions") else {
            continue;
        };
        out.extend(parse_ids(&cj));
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// 大师赛容器的赛季标识：它自己比赛 id 的最小值。
///
/// **不能用 `current_qual_tag`**：那个函数返回的是**最老**的资格赛 tag（排序后取
/// `.first()`），拿来当幂等键会让每个新赛季都命中上一年那条键、之后永远跳过
/// （实测存档里最老是 1355）。容器自己的 Match id 每季都是新分配的，天然唯一。
pub(crate) fn masters_season_tag(ctx: &StableServerCtx<'_>, cid: usize) -> Option<usize> {
    ["group_matches", "tournament_matches"]
        .iter()
        .filter_map(|f| ctx.record_get_json(RecordKindV1::TournamentCompetition, cid, f))
        .flat_map(|j| parse_ids(&j))
        .min()
}

/// 每季把大师赛容器的 CN 席位换成官方最终名次前 n 队。
///
/// **这把锁分两把，语义不同**（2026-12-03 自审踩到，别合并）：
///   - `masters_fix_{tag}`（`tag` = 容器自己比赛 id 的最小值，见
///     `masters_season_tag`）：**收工锁**。只在这一届**已开打/已结束**时落 ——
///     那之后引擎不会再改阵容，本季确实没得做了。
///   - `masters_notice_{tag}`：**报喜锁**，只保证新闻只推一次。
/// 开打前**绝不落收工锁**：引擎在开赛那一刻可能按自己的种子表重新播种
/// （它认的是 CompetitionRank），把我们的修正覆盖掉。所以只要还没开打，
/// 每个 tick 都复查一遍（`write_masters_cn_slots` 幂等，已一致时返回
/// `AlreadyOk` 不写数据）。
///
/// 与 `maybe_write_challengers` 的不同点：**不等资格赛定稿**，只要容器建出来
/// 且没开打就写，因为大师赛 5/4 抽签、5/10 开赛，而资格赛要到 11 月才结束。
///
/// ⚠️ **每个容器各自挑名次赛季**：引擎会提前把下一届的大师赛容器也建出来，
/// 用「当前赛季」的名次写它就会把今年冠军塞进去年大师赛。见
/// `final_rank_teams_before`。
pub(crate) fn maybe_fix_masters_cn(ctx: &mut StableServerCtx<'_>) {
    if !FIX_MASTERS_CN {
        return;
    }
    let comps = masters_comps(ctx);
    if comps.is_empty() {
        return; // 本届还没抽签建容器（仅 1 次缓存 FFI，绝不在空表上锁死 masters_done）
    }
    let done_hit = lock_played()
        .masters_done
        .as_ref()
        .map_or(false, |d| *d == comps);
    if done_hit {
        return;
    }
    let mut lines: Vec<String> = Vec::new();
    let mut changed = 0usize;
    let mut pending = false; // 还有容器没抽签/没名次 ⇒ 诊断里标「等待中」
    let mut all_locked = true;
    for &cid in &comps {
        let Some(tag) = masters_season_tag(ctx, cid) else {
            pending = true;
            all_locked = false;
            lines.push(format!("cid{cid}: 还没抽签/无比赛"));
            continue;
        };
        let key = format!("{MASTERS_FIX_PREFIX}{tag}");
        if ctx.save_get_string(&key).as_deref() == Some(MASTERS_FIX_VER) {
            lines.push(format!("cid{cid}: 已修过（{tag}）"));
            continue;
        }
        // 先判「改不了了」：历史届容器永远拿不到名次，若不先判死，它会永远
        // 把诊断挂在 pending 上（看起来像这个 mod 卡住了）。
        if masters_container_locked(ctx, cid) {
            lines.push(format!("cid{cid}: 已开打/已结束⇒不动"));
            ctx.save_set_string(&key, MASTERS_FIX_VER);
            continue;
        }
        let Some(deadline) = comp_first_day(ctx, cid) else {
            pending = true;
            all_locked = false;
            lines.push(format!("cid{cid}: 读不到开赛日"));
            continue;
        };
        // 名次来源：`source` 是那届季后赛的末日；主名次由 `final_rank_teams_before` 按容器开赛日挑出，
        // 若容器 CN 席位极多超过 10 席则自动顺延补齐到全 18 队（A5/A6 + B 组）。
        let Some((source, mut rank)) = final_rank_teams_before(ctx, &deadline) else {
            pending = true;
            all_locked = false;
            lines.push(format!("cid{cid}: 等 {deadline} 之前的官方名次"));
            continue;
        };
        if let Some((_, full)) = cn_spring_rank_before(ctx, &deadline) {
            if full.len() > rank.len() {
                rank = full;
            }
        }
        match write_masters_cn_slots(ctx, cid, &rank) {
            MastersFix::Wrote(n) => {
                changed += n;
                all_locked = false;
                lines.push(format!("cid{cid}: 换 {n} 支（名次源 {source}）"));
                // ⚠️ **不落幂等键**：引擎可能在开赛那一刻按自己的种子表重新播种
                // （它认的是 CompetitionRank），那时我们写进去的修正就被覆盖。
                // 只要容器还没开打，每个 tick 都复查一次；`write_masters_cn_slots`
                // 是幂等的（已是目标名单 ⇒ AlreadyOk），复查本身不改数据。
                // 键只在容器**已开打**时落（见 Locked 分支），那之后引擎不会再改。
                // 新闻只推一次（每个 tick 复查会把这里跑很多遍）。
                let notice = format!("{MASTERS_NOTICE_PREFIX}{tag}");
                if ctx.save_get_string(&notice).as_deref() != Some(MASTERS_FIX_VER) {
                    ctx.save_set_string(&notice, MASTERS_FIX_VER);
                    let m_msg = format!(
                        "按统一季后赛官方最终名次（{} 结束的那一届），替换了大师赛容器 cid={cid} 的 {n} 个 CN 席位。",
                        source,
                    );
                    for &tid in &all_real_kpl_team_ids(ctx) {
                        ctx.news_push(tid, "世界挑战者杯 CN 席位已按官方名次重排", &m_msg, "KPL");
                    }
                }
            }
            MastersFix::AlreadyOk => {
                // 同样不落收工锁（同上：开打前可能被引擎播种覆盖，要持续复查）。
                all_locked = false;
                lines.push(format!("cid{cid}: 已是官方名次（待开打）"));
            }
            MastersFix::NotDrawn => {
                pending = true;
                all_locked = false;
                lines.push(format!("cid{cid}: team_seeds 还没写"));
            }
            MastersFix::Mismatch => {
                // 不落键：下个 tick 重试（赛区读不到时是暂时的；真对上不齐时
                // 宁可不改也不能把错名单锁死）。
                pending = true;
                all_locked = false;
                lines.push(format!("cid{cid}: CN 席位/名次对不上⇒等下个 tick"));
            }
            MastersFix::Locked => {
                // 已开打 ⇒ 这届没戏了，落键免得每 tick 重扫全部比赛。
                lines.push(format!("cid{cid}: 已开打⇒不动"));
                ctx.save_set_string(&key, MASTERS_FIX_VER);
            }
        }
    }
    if all_locked {
        lock_played().masters_done = Some(comps);
    }
    save_diag_if_changed(
        ctx,
        "kpl_diag_masters",
        &format!(
            "换{}支{} | {}",
            changed,
            if pending { "（等抽签/名次）" } else { "" },
            lines.join("; ")
        ),
    );
}

