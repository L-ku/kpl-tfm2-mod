use crate::*;

// ============================ SAB 分组 ============================
// 真实 KPL SAB：不抽签、按强弱分组。**分组靠 data_setting 顺序**——把 TACC 的
// 18 队按实力（资金）排好，引擎会自动按顺序拆成 3 个 competition（各 6 队）=
// S/A/B 三组。Rust 侧只做两件安全的事：
//   1. set_bo 设常规赛 BO5、季后赛 BO7（改 need_win，已验证安全）；
//   2. dump_sab 把当前分组/名次写到桌面。
// （旧的 `record_last_season` 已删除：它写的 `last_season_rank` 键全代码无人读取，
//   真正的分组依据是 `rr_rank_{tag}_{round}`，见 maybe_reset_rounds。）
// ⚠️ 绝不重写 Match 的 team1/team2 或 competition 的 standings —— 会把引擎的
//    team→competition 索引搞坏、直接卡死（2026-10-12 踩过坑）。

#[derive(Clone, Copy)]
pub(crate) struct StandRow {
    pub(crate) team: usize,
    pub(crate) win: i64,
    pub(crate) lose: i64,
    pub(crate) set_win: i64,
    pub(crate) set_lose: i64,
}

/// 取 JSON 对象里某个整数字段，例如 `{"win":3}` 里取 "win"。
pub(crate) fn field_i64(obj: &str, key: &str) -> Option<i64> {
    let needle = format!("\"{}\":", key);
    let pos = obj.find(&needle)?;
    let rest = obj[pos + needle.len()..].trim_start();
    let mut chars = rest.chars().peekable();
    let mut neg = false;
    if chars.peek() == Some(&'-') {
        neg = true;
        chars.next();
    }
    let mut v: i64 = 0;
    let mut any = false;
    for c in chars {
        if let Some(d) = c.to_digit(10) {
            v = v * 10 + d as i64;
            any = true;
        } else {
            break;
        }
    }
    any.then_some(if neg { -v } else { v })
}

/// 解析 standings 形如 `{"10":{"win":0,"set_win":0,"set_lose":0,...},...}`。
pub(crate) fn parse_standings(json: &str) -> Vec<StandRow> {
    let mut rows = Vec::new();
    let b = json.as_bytes();
    let mut i = 0usize;
    while i < b.len() {
        if b[i] != b'"' {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        let mut team: Option<usize> = Some(0);
        while j < b.len() && b[j] != b'"' {
            if b[j].is_ascii_digit() {
                team = team
                    .and_then(|t| t.checked_mul(10))
                    .and_then(|t| t.checked_add((b[j] - b'0') as usize));
            } else {
                team = None;
            }
            j += 1;
        }
        if j >= b.len() || b[j] != b'"' {
            i += 1;
            continue;
        }
        let mut k = j + 1;
        while k < b.len() && (b[k] as char).is_whitespace() {
            k += 1;
        }
        if k >= b.len() || b[k] != b':' {
            i += 1;
            continue;
        }
        k += 1;
        while k < b.len() && (b[k] as char).is_whitespace() {
            k += 1;
        }
        if k >= b.len() || b[k] != b'{' {
            i += 1;
            continue;
        }
        let start = k;
        let mut depth = 0usize;
        while k < b.len() {
            match b[k] {
                b'{' => depth += 1,
                b'}' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
            k += 1;
        }
        let obj = &json[start..=k.min(b.len() - 1)];
        if let Some(tid) = team {
            rows.push(StandRow {
                team: tid,
                win: field_i64(obj, "win").unwrap_or(0),
                lose: field_i64(obj, "lose").unwrap_or(0),
                set_win: field_i64(obj, "set_win").unwrap_or(0),
                set_lose: field_i64(obj, "set_lose").unwrap_or(0),
            });
        }
        i = k + 1;
    }
    rows
}

/// CN KPL（region_id=1，S/A/B 三个联赛）的 competition id，按 finalized 过滤。
pub(crate) fn cn_d1_comps(ctx: &StableServerCtx<'_>, want_finalized: bool) -> Vec<usize> {
    if let Some(v) = lock_tick().cn_comps.get(&want_finalized).cloned() {
        return v;
    }
    let v = cn_d1_comps_uncached(ctx, want_finalized);
    lock_tick().cn_comps.insert(want_finalized, v.clone());
    v
}

pub(crate) fn cn_d1_comps_uncached(ctx: &StableServerCtx<'_>, want_finalized: bool) -> Vec<usize> {
    let mut comps = Vec::new();
    for lid in ctx.record_ids(RecordKindV1::League) {
        let region = ctx
            .record_get_json(RecordKindV1::League, lid, "region_id")
            .and_then(|s| s.parse::<i64>().ok());
        if region == Some(1) || region == Some(5) { // CN1(region1) + CN2(region5，原日本)
            if let Some(c) = ctx.record_get_json(RecordKindV1::League, lid, "competitions") {
                for cid in parse_ids(&c) {
                    let fin = ctx
                        .record_get_json(RecordKindV1::LeagueCompetition, cid, "finalized")
                        .map(|s| s.trim() == "true")
                        .unwrap_or(false);
                    if fin == want_finalized {
                        comps.push(cid);
                    }
                }
            }
        }
    }
    comps.sort_unstable();
    comps.dedup();
    comps
}

/// 当前活跃赛季（未 finalized）的 CN KPL competition id，按 id 升序（= S/A/B 顺序）。
pub(crate) fn cn_d1_competitions(ctx: &StableServerCtx<'_>) -> Vec<usize> {
    cn_d1_comps(ctx, false)
}

/// 纯逻辑：计算某联赛是否需要从双循环/超额赛程裁成单循环。
///
/// 返回 `Some(target_matches)` 表示应裁至 `target_matches` 场；`None` 表示无需裁切（幂等）：
/// - 正常偶/奇数队双循环（如 10 队 90 场 → 45 场、11 队 110 场 → 55 场）；
/// - 0.8.0 自建队 Expansion 模式（11 队 K甲）：引擎按原版 18 轮日历生成 `90` 场（而非 `11*10=110`），
///   旧版 `ids.len() != double_rr` 会漏裁导致 K甲 拖到 4 月下旬打不完常规赛；此处识别
///   `n > 10 && match_count == 90 && single_rr < 90` 并裁至完整单循环 `single_rr`（11 队 = 55 场）。
pub(crate) fn single_rr_target(n: usize, match_count: usize) -> Option<usize> {
    if n < 2 || match_count <= 45 {
        return None;
    }
    let single_rr = n * (n - 1) / 2;
    let double_rr = n * (n - 1);
    if match_count == double_rr {
        Some(single_rr)
    } else if n > 10 && match_count == 90 && single_rr < match_count {
        Some(single_rr)
    } else {
        None
    }
}

/// 纯逻辑：单循环所需轮数（偶数队 `n - 1` 轮，如 10 队 = 9 轮；奇数队加轮空槽位需 `n` 轮，如 11 队 = 11 轮）。
pub(crate) fn single_rr_rounds(n: usize) -> usize {
    if n < 2 {
        0
    } else if n % 2 == 0 {
        n - 1
    } else {
        n
    }
}

/// 单循环：把 LeagueCompetition 的 matches 从双循环砍成单循环（前 N*(N-1)/2 场）。
/// 10 队联赛双循环 90 场 → 45 场（9 轮）；11 队自建队 K甲 90/110 场 → 55 场（11 轮）。
/// 幂等：只在 matches 仍满足双循环或 11 队 90 场截断形态时裁切，否则跳过。
pub(crate) fn make_single_rr(ctx: &mut StableServerCtx<'_>) {
    let mut max_rounds = 0usize;
    for cid in ctx.record_ids(RecordKindV1::LeagueCompetition) {
        let Some(matches) = ctx.record_get_json(RecordKindV1::LeagueCompetition, cid, "matches") else {
            continue;
        };
        let ids = parse_ids(&matches);
        if ids.is_empty() {
            continue;
        }
        // 队伍数 N = standings 的键数（正常 10 队 → 10，自建队 K甲 → 11）。
        // ⚠️ SAB 的积分表会被 mod 缩成 6 真队，此时 N=6，不能按 N=6 裁 45 场（见 single_rr_target）。
        let n = ctx
            .record_get_json(RecordKindV1::LeagueCompetition, cid, "standings")
            .map(|s| parse_standings(&s).len())
            .unwrap_or(0);
        if n < 2 {
            continue;
        }
        max_rounds = max_rounds.max(single_rr_rounds(n)); // 10 队 → 9 轮，11 队 → 11 轮
        let Some(single_rr) = single_rr_target(n, ids.len()) else {
            continue; // 已是单循环（45/55）/ 附加卡位赛（49）或不是双循环：不动
        };
        let json = format!(
            "[{}]",
            ids[..single_rr].iter().map(|x| x.to_string()).collect::<Vec<_>>().join(",")
        );
        rec_set_json(ctx, RecordKindV1::LeagueCompetition, cid, "matches", &json);
        // 新砍掉的 return-leg match 改到 2099-12-31（未来）：清幽灵轮 + 让引擎永不把它
        // 当「due」的过去赛程。⚠️ 之前错设成 2000-01-01（过去），引擎会把 540 个过去日期的
        // 孤儿当欠赛一格格补打，卡在同一天打不同队。
        for &mid in &ids[single_rr..] {
            park_unplayed_match(ctx, mid);
        }
    }
    if max_rounds >= 2 {
        // 全局 YearSchedule 是所有联赛共用的：SAB 缩成 6 队后不能裁到 5 轮，
        // 正常 10 队固定 9 轮，存在 11 队自建队 K甲 时自动保留 11 轮。
        trim_year_schedule(ctx, max_rounds.max(9));
    }
    heal_orphan_dates(ctx);
}

/// 孤儿比赛停放日期：把不打的冗余/未开打场次推到 2099-12-31，引擎自然不会触发。
pub(crate) const ORPHAN_PARK_DATE: &str = "2099-12-31T00:00:00";

/// 这场比赛是否已经打完或至少打出了 1 小局回放（系列赛进行中也不能中途改 BO / 改大名单 / 改期）。
pub(crate) fn match_has_any_set(ctx: &StableServerCtx<'_>, mid: usize) -> bool {
    if is_played(ctx, mid) {
        return true;
    }
    ctx.record_get_json(RecordKindV1::Match, mid, "replays")
        .map(|j| !parse_ids(&j).is_empty())
        .unwrap_or(false)
}

/// 纯逻辑：仅**未完赛且未开任何小局**的比赛允许被送回 `2099-12-31` 孤儿区或重排赛程。
///
/// 引擎 `squad_talk` 收集近 60 天已完成比赛时只检查 `date >= today - 60d`（无 `<= today` 上界），
/// 并按日期升序取最后一场判断是否昨天输球（`date >= yesterday 09:00`）。若把已打完的比赛改成
/// `2099-12-31`，它会永远排在所有真实比赛之后，每天过日都被当成「昨天刚打完」，在无赛日甚至
/// 连胜期间反复触发败后对话（`talk.g03`/`talk.t09`/`talk.g02`）并压掉连胜/MVP 对话。
pub(crate) fn should_park_match_to_orphan(is_played: bool, has_any_set: bool) -> bool {
    !is_played && !has_any_set
}

/// 比赛是否处于可安全改写的未开打状态（未完赛且无任何小局回放）。
pub(crate) fn match_is_mutable(ctx: &StableServerCtx<'_>, mid: usize) -> bool {
    should_park_match_to_orphan(is_played(ctx, mid), match_has_any_set(ctx, mid))
}

/// 安全地把**尚未开打**的比赛送回 `2099-12-31` 孤儿区；已开打或已完赛则拒绝改期并返回 `false`。
pub(crate) fn park_unplayed_match(ctx: &mut StableServerCtx<'_>, mid: usize) -> bool {
    if !match_is_mutable(ctx, mid) {
        return false;
    }
    if match_date(ctx, mid) == ORPHAN_PARK_DATE {
        return true;
    }
    rec_set_string(ctx, RecordKindV1::Match, mid, "date", ORPHAN_PARK_DATE)
}

/// 统一领域写入口：修改**未开打**比赛的 `date`。
///
/// 硬不变量：
/// - 绝不允许对已完赛或已开打任何一小局的比赛改期（包括改到 `2099-*` 或其它日期）；
/// - 目标日期与现值一致时幂等跳过，避免无谓 FFI 与脏档标记。
pub(crate) fn match_set_date(ctx: &mut StableServerCtx<'_>, mid: usize, date: &str) -> bool {
    if !match_is_mutable(ctx, mid) {
        return false;
    }
    if match_date(ctx, mid) == date {
        return true;
    }
    rec_set_string(ctx, RecordKindV1::Match, mid, "date", date)
}

/// 历史日期自愈专用写入口：仅允许把当前日期为 `2099-*` 的记录修复成非 `2099` 真实历史日期。
pub(crate) fn match_repair_historical_date(
    ctx: &mut StableServerCtx<'_>,
    mid: usize,
    real_date: &str,
) -> bool {
    if real_date.starts_with("2099") || !match_date(ctx, mid).starts_with("2099") {
        return false;
    }
    rec_set_string(ctx, RecordKindV1::Match, mid, "date", real_date)
}

/// 只在值确实不同且比赛尚未开局时写 `need_win`，避免每次读档标脏或篡改已开打/已结束场次的赛制。
pub(crate) fn set_need_win(ctx: &mut StableServerCtx<'_>, mid: usize, want: &str) {
    let cur = ctx
        .record_get_json(RecordKindV1::Match, mid, "need_win")
        .unwrap_or_default();
    if cur.trim() != want && !match_has_any_set(ctx, mid) {
        rec_set_json(ctx, RecordKindV1::Match, mid, "need_win", want);
    }
}

/// 统一领域写入口：修改**未开打**比赛的 `team1` 或 `team2` JSON 引用。
pub(crate) fn match_set_side_json(
    ctx: &mut StableServerCtx<'_>,
    mid: usize,
    field: &str,
    want_json: &str,
) -> bool {
    if (field != "team1" && field != "team2") || !match_is_mutable(ctx, mid) {
        return false;
    }
    rec_set_json(ctx, RecordKindV1::Match, mid, field, want_json)
}

/// 统一领域写入口：将**未开打**比赛的对阵双方设为两支明确队（`{"Normal": id}`）。
pub(crate) fn set_match_teams(ctx: &mut StableServerCtx<'_>, mid: usize, a: usize, b: usize) -> bool {
    let ok1 = match_set_side_json(ctx, mid, "team1", &format!("{{\"Normal\":{}}}", a));
    let ok2 = match_set_side_json(ctx, mid, "team2", &format!("{{\"Normal\":{}}}", b));
    ok1 && ok2
}

/// 统一领域写入口：借孤儿槽位落地自定义正式赛（卡位赛 / 席位赛 / 擂台赛 / BO1 / 突围赛）。
///
/// 硬不变量：只允许激活未开打槽位，且禁止写入 `2099-*` 日期；原子设置双方、正式赛标志、
/// 5v5 规则、`need_win` 与比赛时间。
pub(crate) fn match_activate_custom(
    ctx: &mut StableServerCtx<'_>,
    mid: usize,
    team1: usize,
    team2: usize,
    need_win: i64,
    date: &str,
) -> bool {
    if need_win <= 0 || date.starts_with("2099") || !match_is_mutable(ctx, mid) {
        return false;
    }
    if !set_match_teams(ctx, mid, team1, team2) {
        return false;
    }
    let ok_p = rec_set_json(ctx, RecordKindV1::Match, mid, "is_practice", "false");
    let ok_r = rec_set_json(ctx, RecordKindV1::Match, mid, "game_rule", "\"Game5V5\"");
    let ok_n = rec_set_json(ctx, RecordKindV1::Match, mid, "need_win", &need_win.to_string());
    let ok_d = rec_set_string(ctx, RecordKindV1::Match, mid, "date", date);
    ok_p && ok_r && ok_n && ok_d
}

/// 统一领域写入口：仅在比赛**已完赛**时标记 `is_practice = true`（用于隐藏前轮 SAB 战绩）。
pub(crate) fn match_mark_played_as_practice(ctx: &mut StableServerCtx<'_>, mid: usize) -> bool {
    is_played(ctx, mid) && rec_set_json(ctx, RecordKindV1::Match, mid, "is_practice", "true")
}

/// 剥离合法历史日期的 `YYYY-MM-DD` 部分；空串或 `2099-*` 视为无效返回 `None`。
pub(crate) fn clean_real_day(s: Option<&str>) -> Option<&str> {
    let d = s?.split('T').next()?;
    if d.len() < 10 || d.starts_with("2099") {
        return None;
    }
    Some(&d[..10])
}

/// 纯逻辑：根据当季 S 组第二轮末日（`matches[29]`）与第三轮首日（`matches[30]`），
/// 还原 4 场卡位赛原本排期的起始日（与 `maybe_cards` 排期口径一致）。
pub(crate) fn recover_card_match_start_day(r2_last_day: Option<&str>, r3_first_day: Option<&str>) -> String {
    let r2 = clean_real_day(r2_last_day);
    let r3 = clean_real_day(r3_first_day);
    match (r3, r2) {
        (Some(r3d), Some(r2d)) => {
            let r3_first = shift_day(r3d, -4);
            let lp_next = shift_day(r2d, 1);
            if lp_next > r3_first && shift_day(&lp_next, 3).as_str() < r3d {
                lp_next
            } else {
                r3_first
            }
        }
        (Some(r3d), None) => shift_day(r3d, -4),
        (None, Some(r2d)) => shift_day(r2d, 1),
        (None, None) => String::from("2025-01-01"),
    }
}

pub(crate) const HEAL_PLAYED_2099_KEY: &str = "heal_played_2099_ver";
pub(crate) const HEAL_PLAYED_2099_VER: &str = "1";

/// 老存档自愈：把旧版 `remove_card_matches` / `maybe_seat_tournament` 误改成 `2099-12-31`
/// 的**已完赛/已开打**场次恢复为真实历史日期，立刻解除每天无赛触发败后战队聊天的问题。
///
/// 必须在 `on_server_start` 的 `START_DONE` 早退之前执行，保证同进程切换不同存档时也能逐档自愈。
pub(crate) fn heal_played_2099_dates(ctx: &mut StableServerCtx<'_>) {
    let keys = ctx.save_keys();
    let mut comp_by_tag: Option<HashMap<usize, Vec<usize>>> = None;
    let mut healed_card = 0usize;
    let mut healed_seat = 0usize;
    let mut healed_other = 0usize;

    // 1. 精确还原历史卡位赛（card_mids_{tag}）的真实比赛日期
    for k in &keys {
        let Some(tag_str) = k.strip_prefix("card_mids_") else {
            continue;
        };
        let Ok(tag) = tag_str.parse::<usize>() else {
            continue;
        };
        let Some(mids) = save_id_list(ctx, k) else {
            continue;
        };
        let need_heal = mids.iter().any(|&mid| {
            match_date(ctx, mid).starts_with("2099")
                && !should_park_match_to_orphan(is_played(ctx, mid), match_has_any_set(ctx, mid))
        });
        if !need_heal {
            continue;
        }
        let table = comp_by_tag.get_or_insert_with(|| {
            let mut map = HashMap::new();
            for cid in ctx.record_ids(RecordKindV1::LeagueCompetition) {
                if let Some(v) = comp_mids(ctx, cid) {
                    if let Some(&first) = v.first() {
                        map.insert(first, v);
                    }
                }
            }
            map
        });
        let r2_last = table
            .get(&tag)
            .and_then(|v| v.get(29))
            .map(|&m| match_date(ctx, m));
        let r3_first = table
            .get(&tag)
            .and_then(|v| v.get(30))
            .map(|&m| match_date(ctx, m));
        let start_day = recover_card_match_start_day(r2_last.as_deref(), r3_first.as_deref());
        for (i, &mid) in mids.iter().enumerate() {
            if match_date(ctx, mid).starts_with("2099")
                && !should_park_match_to_orphan(is_played(ctx, mid), match_has_any_set(ctx, mid))
            {
                let want = format!("{}T19:00:00", shift_day(&start_day, i as i64));
                if match_repair_historical_date(ctx, mid, &want) {
                    healed_card += 1;
                }
            }
        }
    }

    // 2. 精确还原历史席位赛（seat_mids_{tag}）的真实比赛日期
    let seat_prefix = format!("{SEAT_SLOT_PREFIX}mids_");
    for k in &keys {
        let Some(tag_str) = k.strip_prefix(&seat_prefix) else {
            continue;
        };
        let Ok(tag) = tag_str.parse::<usize>() else {
            continue;
        };
        let Some(mids) = save_id_list(ctx, k) else {
            continue;
        };
        let seat_day_raw = ctx.save_get_string(&format!("{SEAT_SLOT_PREFIX}day_{tag}"));
        let seat_day = clean_real_day(seat_day_raw.as_deref()).unwrap_or("2025-01-01");
        for (i, &mid) in mids.iter().enumerate() {
            if match_date(ctx, mid).starts_with("2099")
                && !should_park_match_to_orphan(is_played(ctx, mid), match_has_any_set(ctx, mid))
            {
                let want = qual_date_at(seat_day, 0, i);
                if match_repair_historical_date(ctx, mid, &want) {
                    healed_seat += 1;
                }
            }
        }
    }

    // 3. 兜底全表扫描（每份存档只扫一次）：清除任何无索引遗留的「2099 已完赛/已开打」记录
    if ctx.save_get_string(HEAL_PLAYED_2099_KEY).as_deref() != Some(HEAL_PLAYED_2099_VER) {
        for mid in ctx.record_ids(RecordKindV1::Match) {
            if match_date(ctx, mid).starts_with("2099")
                && !should_park_match_to_orphan(is_played(ctx, mid), match_has_any_set(ctx, mid))
                && match_repair_historical_date(ctx, mid, "2025-01-01T00:00:00")
            {
                healed_other += 1;
            }
        }
        ctx.save_set_string(HEAL_PLAYED_2099_KEY, HEAL_PLAYED_2099_VER);
    }

    let total = healed_card + healed_seat + healed_other;
    if total > 0 {
        ctx.save_set_string(
            "kpl_diag_heal_2099",
            &format!("healed={total} (card={healed_card} seat={healed_seat} other={healed_other})"),
        );
    }
}

/// 自愈：把所有 date 以 "2000-" 开头的未开打 Match（之前被错设成 2000-01-01 的孤儿）改回
/// 2099-12-31。合法比赛日期都在 2026+，不存在 2000 年的，所以只精确匹配这个错值，
/// 不会误伤杯赛/季后赛/练习赛等其他 Match 记录；已开打/已完赛场次绝不改到 2099。
pub(crate) fn heal_orphan_dates(ctx: &mut StableServerCtx<'_>) {
    for mid in ctx.record_ids(RecordKindV1::Match) {
        if match_date(ctx, mid).starts_with("2000-") {
            park_unplayed_match(ctx, mid);
        }
    }
}

/// 裁掉 YearSchedule 里超出单循环轮数的 LeagueMatch 事件（10 队单循环 9 轮 = round 0..8，
/// 删掉 round >= 9 的 9..17）。matches 砍到 45 后 YearSchedule 仍写 18 轮，实测引擎对 round >= 9
/// 的事件是「跳过不扣分」（不崩），但日历上会空转 9 轮。这里把整条
/// `[日期,{"LeagueMatch":{"index":N,"round":R}}]` 删掉，让日历和 matches 一致。幂等：删过一次后没得删。
pub(crate) fn trim_year_schedule(ctx: &mut StableServerCtx<'_>, keep_rounds: usize) {
    for sid in ctx.record_ids(RecordKindV1::YearSchedule) {
        let Some(sched) = ctx.record_get_json(RecordKindV1::YearSchedule, sid, "schedules") else {
            continue;
        };
        let needle = "{\"LeagueMatch\":";
        let mut removes: Vec<(usize, usize)> = Vec::new(); // (start_incl, end_excl)
        let mut from = 0usize;
        while let Some(rel) = sched[from..].find(needle) {
            let p = from + rel; // '{' of {"LeagueMatch":
            // 事件对象内无 ']'，故条目结尾 ']' = p 之后第一个 ']'
            let close = p + sched[p..].find(']').unwrap_or(sched.len() - p);
            if let Some(round) = field_i64(&sched[p..close], "round") {
                if round >= keep_rounds as i64 {
                    // 条目开头 '[' = p - 14（"[\"YYYY-MM-DD\"," 固定 14 字节）
                    let start = p.saturating_sub(14);
                    let mut s = start;
                    // 吞掉紧贴的前导逗号，避免留下 ",,"
                    if s > 0 && sched.as_bytes().get(s - 1) == Some(&b',') {
                        s -= 1;
                    }
                    removes.push((s, close + 1));
                }
            }
            from = close + 1;
        }
        if removes.is_empty() {
            continue;
        }
        removes.sort_by(|a, b| b.0.cmp(&a.0));
        let mut out = sched.clone();
        for (s, e) in removes {
            out.replace_range(s..e, "");
        }
        rec_set_json(ctx, RecordKindV1::YearSchedule, sid, "schedules", &out);
    }
}

/// 根据 competition id 反查所属联赛名（TACC/TACC2/TACJ/TACJ2...）。
/// 缓存版：第一次查会把「全部 League 的 competitions → 联赛名」一次建成表，
/// 同一 tick 里后续的 cid 直接命中。旧写法每查一个 cid 就要把全部 League
/// 连同 competitions 数组读一遍，而 `sab_comps` 本身又是逐容器调它。
pub(crate) fn comp_league_name(ctx: &StableServerCtx<'_>, cid: usize) -> Option<String> {
    if let Some(m) = lock_tick().comp_league_map.clone() {
        return m.get(&cid).cloned().flatten();
    }
    let mut m: HashMap<usize, Option<String>> = HashMap::new();
    for lid in ctx.record_ids(RecordKindV1::League) {
        let Some(c) = ctx.record_get_json(RecordKindV1::League, lid, "competitions") else {
            continue;
        };
        let name = ctx.record_get_string(RecordKindV1::League, lid, "name");
        for cid in parse_ids(&c) {
            // 旧实现返回「第一个」命中 cid 的联赛；这里保持一致（先到先得），
            // 万一两个联赛引用了同一个 competition 也不会换掉结果。
            m.entry(cid).or_insert_with(|| name.clone());
        }
    }
    let got = m.get(&cid).cloned().flatten();
    lock_tick().comp_league_map = Some(m);
    got
}

pub(crate) fn team_name(ctx: &StableServerCtx<'_>, tid: usize) -> String {
    if let Some(v) = lock_tick().team_name.get(&tid).cloned() {
        return v;
    }
    let v = ctx
        .record_get_string(RecordKindV1::Team, tid, "name")
        .unwrap_or_else(|| format!("#{}", tid));
    // 队名可能被 rename_china / rename_cn_all 改，但那些都是写操作、会清缓存。
    lock_tick().team_name.insert(tid, v.clone());
    v
}

/// 带缓存的 `Team.league_id`。
pub(crate) fn team_league(ctx: &StableServerCtx<'_>, t: usize) -> Option<usize> {
    if let Some(v) = lock_tick().team_league.get(&t).copied() {
        return v;
    }
    let v = ctx
        .record_get_json(RecordKindV1::Team, t, "league_id")
        .and_then(|s| s.trim().parse::<usize>().ok());
    lock_tick().team_league.insert(t, v);
    v
}

