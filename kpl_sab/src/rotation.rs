use crate::*;

// ================ 年总种子分组 + 7 人锁定大名单 + 大师轮换 + 5Ban 检测 ================

pub(crate) const CHAMP_SEED_VER_PREFIX: &str = "champ_seed_v1_";
pub(crate) const ROT_BOARD_KEY: &str = "kpl_rot_board";
pub(crate) const ROT_R7_PREFIX: &str = "rot_r7_";
pub(crate) const ROT_LOCK_PREFIX: &str = "rot_lock_";
pub(crate) const ROT_PARK_PREFIX: &str = "rot_park_";
pub(crate) const ROT_POL_PREFIX: &str = "rot_pol_";
pub(crate) const ROT_FATIGUE_PREFIX: &str = "rot_fat_";

/// `make_trainee` 给多余凑数替补压的能力上限（42..=56）。
/// 自动组建年总 7 人大名单时排除 `<= 56` 的凑数青训，防止把 45 分青训强塞进必上名单。
pub(crate) const TRAINEE_MAX_OVR: i64 = 56;
pub(crate) const ROT_MAX_SQUAD: usize = 7;
pub(crate) const ROT_MIN_SQUAD: usize = 5;

pub(crate) fn join_csv_ids(ids: &[usize]) -> String {
    ids.iter()
        .map(|x| x.to_string())
        .collect::<Vec<_>>()
        .join(",")
}

/// 将本届年总容器对应的 16 强与前 8 直进名单直接绑在容器 `cid` 名下，跨季永不串号。
pub(crate) fn save_champ_direct8_meta(ctx: &mut StableServerCtx<'_>, cid: usize, final16: &[usize]) {
    if final16.len() < DIRECT_RANK_HI {
        return;
    }
    let d8 = join_csv_ids(&final16[..DIRECT_RANK_HI]);
    let f16 = join_csv_ids(final16);
    let kd = format!("rot_d8_cid_{cid}");
    let kf = format!("rot_f16_cid_{cid}");
    if ctx.save_get_string(&kd).as_deref() != Some(d8.as_str()) {
        ctx.save_set_string(&kd, &d8);
    }
    if ctx.save_get_string(&kf).as_deref() != Some(f16.as_str()) {
        ctx.save_set_string(&kf, &f16);
    }
}

/// 当前活跃（已抽签、未 finalized 且非全部 2099 废弃）的年总保留容器 `cid`。
///
/// ⚠️ 空 `group_matches`（引擎在年初预建但尚未抽签的空壳容器）绝不能视为活跃，
/// 否则 1~11 月也会误判进入年总活跃期。
pub(crate) fn active_champions_keeper(ctx: &StableServerCtx<'_>) -> Option<usize> {
    let mut cands: Vec<usize> = Vec::new();
    for cid in champions_comps(ctx) {
        let fin = ctx
            .record_get_json(RecordKindV1::TournamentCompetition, cid, "finalized")
            .as_deref()
            == Some("true");
        if fin {
            continue;
        }
        let gms = ctx
            .record_get_json(RecordKindV1::TournamentCompetition, cid, "group_matches")
            .map(|j| parse_ids(&j))
            .unwrap_or_default();
        let has_live_date = !gms.is_empty()
            && gms
                .iter()
                .any(|&m| !match_date(ctx, m).starts_with("2099"));
        if has_live_date {
            cands.push(cid);
        }
    }
    pick_champions_keeper(&cands)
}

/// 最新一届已定稿出 `qual_teams_{tag}`（16 队齐全）且尚未完赛的赛季 tag。
///
/// ⚠️ 不能直接用 `current_qual_tag`（那会取 `.first()` 最老的一届，第二年起停在第一年）。
/// - 若存在已抽签未完赛的年总容器 `active_cid`：严格匹配该容器年份的 `qual_day_{tag}`（不匹配则返回 `None`，绝不回退旧届）。
/// - 若 `active_cid` 为 `None`：跳过已写入过年总容器（`final16_{tag}` 已存在）或所属年份年总已 `finalized` 的历史 `tag`；
///   确保 1~11 月日常推档立即返回 `None`，而 11 月中旬资格赛刚定稿至 12 月初抽签前仍能准确识别当年新出炉的 16 强。
pub(crate) fn latest_finalized_qual_tag(
    ctx: &StableServerCtx<'_>,
    active_cid: Option<usize>,
) -> Option<(usize, Vec<usize>)> {
    let cid_year: Option<String> = active_cid.and_then(|cid| {
        let mj = ctx.record_get_json(RecordKindV1::TournamentCompetition, cid, "group_matches")?;
        parse_ids(&mj)
            .into_iter()
            .filter_map(|m| {
                let d = match_date(ctx, m);
                (d.len() >= 4 && !d.starts_with("2099")).then(|| d[..4].to_string())
            })
            .min()
    });
    let finalized_years: HashSet<String> = if cid_year.is_none() {
        let mut yrs = HashSet::new();
        for cid in champions_comps(ctx) {
            let fin = ctx
                .record_get_json(RecordKindV1::TournamentCompetition, cid, "finalized")
                .as_deref()
                == Some("true");
            if !fin {
                continue;
            }
            if let Some(mj) =
                ctx.record_get_json(RecordKindV1::TournamentCompetition, cid, "group_matches")
            {
                for m in parse_ids(&mj) {
                    let d = match_date(ctx, m);
                    if d.len() >= 4 && !d.starts_with("2099") {
                        yrs.insert(d[..4].to_string());
                    }
                }
            }
        }
        yrs
    } else {
        HashSet::new()
    };
    let tags = existing_qual_tags(ctx);
    let mut best: Option<(usize, Vec<usize>)> = None;
    for tag in tags {
        let Some(teams) = save_id_list(ctx, &format!("{QUAL_SLOT_PREFIX}teams_{tag}")) else {
            continue;
        };
        if teams.len() != FINAL_TEAMS {
            continue;
        }
        let qday = ctx
            .save_get_string(&format!("{QUAL_SLOT_PREFIX}day_{tag}"))
            .unwrap_or_default();
        if let Some(ref want_y) = cid_year {
            if qday.starts_with(want_y.as_str()) {
                best = Some((tag, teams));
            }
            continue;
        }
        if ctx.save_get_string(&format!("final16_{tag}")).is_some() {
            continue;
        }
        if qday.len() >= 4 && finalized_years.contains(&qday[..4]) {
            continue;
        }
        best = Some((tag, teams));
    }
    best
}

/// 独立幂等的年总种子分组修补：
/// 即使读入的是 2.0.5 已落过 `final16_{tag}=done` 但年总尚未开赛的老存档，
/// 也会自动将 4 个小组修补为「每组 2 直进 + 2 资格赛、且榜一榜二不同组」。
pub(crate) fn maybe_rebalance_champions_groups(ctx: &mut StableServerCtx<'_>) {
    let Some(cid) = active_champions_keeper(ctx) else {
        return;
    };
    let already_done = lock_played().champ_rebalanced.contains(&cid);
    if already_done {
        return;
    }
    let ver_key = format!("{CHAMP_SEED_VER_PREFIX}{cid}");
    if ctx.save_get_string(&ver_key).is_some() {
        lock_played().champ_rebalanced.insert(cid);
        return;
    }
    let final16 = save_id_list(ctx, &format!("rot_f16_cid_{cid}"))
        .filter(|v| v.len() == FINAL_TEAMS)
        .or_else(|| latest_finalized_qual_tag(ctx, Some(cid)).map(|(_, t)| t));
    let Some(final16) = final16 else {
        return;
    };
    save_champ_direct8_meta(ctx, cid, &final16);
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
    if fin || gms.iter().chain(tms.iter()).any(|&m| match_has_any_set(ctx, m)) {
        ctx.save_set_string(&ver_key, "skip_started");
        lock_played().champ_rebalanced.insert(cid);
        return;
    }
    let Some(groups_json) =
        ctx.record_get_json(RecordKindV1::TournamentCompetition, cid, "groups")
    else {
        return;
    };
    let Some(cg) = parse_cup_groups(&groups_json) else {
        return;
    };
    let Some(map) = plan_champions_group_map(&cg, &final16) else {
        return;
    };
    if !map.is_empty() {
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
    }
    ctx.save_set_string(&ver_key, "1");
    lock_played().champ_rebalanced.insert(cid);
}

/// 一队现役候选选手纯数据结构（供 7 人名单预填与合法性校验复用，方便单测）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RosterCand {
    pub(crate) id: usize,
    pub(crate) lanes: [i64; 5],
    pub(crate) max_ovr: i64,
    pub(crate) primary_lane: usize,
    pub(crate) preferred_starter: bool,
}

impl RosterCand {
    pub(crate) fn from_lanes(id: usize, lanes: [i64; 5], preferred_starter: bool) -> Self {
        let mut best_lane = 0usize;
        let mut max_ovr = lanes[0];
        for (i, &v) in lanes.iter().enumerate().skip(1) {
            if v > max_ovr {
                max_ovr = v;
                best_lane = i;
            }
        }
        Self {
            id,
            lanes,
            max_ovr,
            primary_lane: best_lane,
            preferred_starter,
        }
    }

    pub(crate) fn is_formal(&self) -> bool {
        self.max_ovr > TRAINEE_MAX_OVR
    }
}

/// 在给定候选池中搜索五路一对一最优首发分配 `[Top, Jungle, Mid, Bottom, Support]`。
///
/// 候选数 <= 16，回溯搜索仅几百步（微秒级），保证任何多位置摇摆阵容都能找到全局最优五路覆盖。
pub(crate) fn best_five_lane_cover(cands: &[RosterCand]) -> Option<[usize; 5]> {
    if cands.len() < ROT_MIN_SQUAD {
        return None;
    }
    // 每个分路只需考虑该分路分数最高的前 5 名候选即可保证全局最优（鸽巢原理：5 路最多占 5 人）。
    let mut top_per_lane: [Vec<usize>; 5] = Default::default();
    for lane in 0..5 {
        let mut idxs: Vec<usize> = (0..cands.len()).collect();
        idxs.sort_by(|&a, &b| {
            let sa = cands[a].lanes[lane] * 4 + if cands[a].preferred_starter { 3 } else { 0 };
            let sb = cands[b].lanes[lane] * 4 + if cands[b].preferred_starter { 3 } else { 0 };
            sb.cmp(&sa).then_with(|| cands[a].id.cmp(&cands[b].id))
        });
        idxs.truncate(5);
        top_per_lane[lane] = idxs;
    }

    let mut best_score = i64::MIN;
    let mut best_pick: Option<[usize; 5]> = None;
    let mut used = vec![false; cands.len()];
    let mut cur = [0usize; 5];

    fn dfs(
        lane: usize,
        cands: &[RosterCand],
        top_per_lane: &[Vec<usize>; 5],
        used: &mut [bool],
        cur: &mut [usize; 5],
        acc: i64,
        best_score: &mut i64,
        best_pick: &mut Option<[usize; 5]>,
    ) {
        if lane == 5 {
            let better = if acc != *best_score {
                acc > *best_score
            } else {
                best_pick.map_or(true, |prev| *cur < prev)
            };
            if better {
                *best_score = acc;
                *best_pick = Some(*cur);
            }
            return;
        }
        for &ci in &top_per_lane[lane] {
            if used[ci] {
                continue;
            }
            used[ci] = true;
            cur[lane] = cands[ci].id;
            let gain =
                cands[ci].lanes[lane] * 4 + if cands[ci].preferred_starter { 3 } else { 0 };
            dfs(
                lane + 1,
                cands,
                top_per_lane,
                used,
                cur,
                acc + gain,
                best_score,
                best_pick,
            );
            used[ci] = false;
        }
    }

    dfs(
        0,
        cands,
        &top_per_lane,
        &mut used,
        &mut cur,
        0,
        &mut best_score,
        &mut best_pick,
    );
    best_pick
}

/// 给定候选子集是否存在一套五路一对一分配，使每一路担任者在该分路均为正式能力（`> TRAINEE_MAX_OVR`）。
pub(crate) fn has_formal_five_lane_cover(cands: &[RosterCand]) -> bool {
    if cands.len() < ROT_MIN_SQUAD {
        return false;
    }
    fn dfs(lane: usize, cands: &[RosterCand], used: &mut [bool]) -> bool {
        if lane == 5 {
            return true;
        }
        for (i, c) in cands.iter().enumerate() {
            if !used[i] && c.lanes[lane] > TRAINEE_MAX_OVR {
                used[i] = true;
                if dfs(lane + 1, cands, used) {
                    return true;
                }
                used[i] = false;
            }
        }
        false
    }
    let mut used = vec![false; cands.len()];
    dfs(0, cands, &mut used)
}

/// 队伍正式大名单容量上限：有 >=7 名正式选手（`OVR > 56`）锁 7 人；
/// 仅 5~6 名正式选手（如桐乡情久 6 真人 + 凑数青训）按实际正式人数封顶，绝不逼上 45 分青训。
pub(crate) fn roster7_cap(cands: &[RosterCand]) -> usize {
    if cands.len() <= ROT_MIN_SQUAD {
        return cands.len();
    }
    let formal_n = cands.iter().filter(|c| c.is_formal()).count();
    formal_n.clamp(ROT_MIN_SQUAD, ROT_MAX_SQUAD).min(cands.len())
}

/// 自动预填最优年总 7 人（或实际正式封顶人数）大名单：
/// 前 5 项为五路主力 `[Top..Support]`，后 0..=2 项为能力最高的正式替补（同分优先覆盖不同主分路）。
pub(crate) fn default_roster7(cands: &[RosterCand]) -> Vec<usize> {
    if cands.is_empty() {
        return Vec::new();
    }
    let cap = roster7_cap(cands);
    let mut pool: Vec<RosterCand> = cands.iter().filter(|c| c.is_formal()).cloned().collect();
    if pool.len() < ROT_MIN_SQUAD {
        let mut extras: Vec<RosterCand> =
            cands.iter().filter(|c| !c.is_formal()).cloned().collect();
        extras.sort_by(|a, b| b.max_ovr.cmp(&a.max_ovr).then_with(|| a.id.cmp(&b.id)));
        for e in extras {
            if pool.len() >= cap {
                break;
            }
            pool.push(e);
        }
    }
    if pool.len() <= ROT_MIN_SQUAD {
        let mut ids: Vec<usize> = pool.iter().map(|c| c.id).collect();
        ids.sort_unstable();
        return ids;
    }
    let starters = match best_five_lane_cover(&pool) {
        Some(s) => s.to_vec(),
        None => pool.iter().take(ROT_MIN_SQUAD).map(|c| c.id).collect(),
    };
    let mut out = starters.clone();
    let mut rem: Vec<&RosterCand> = pool
        .iter()
        .filter(|c| !out.contains(&c.id))
        .collect();
    rem.sort_by(|a, b| b.max_ovr.cmp(&a.max_ovr).then_with(|| a.id.cmp(&b.id)));
    let mut used_sub_lanes: Vec<usize> = Vec::new();
    // 能力相近（<=2 分差距）时优先覆盖不同主位置，增强实战局间轮换弹性。
    while out.len() < cap && !rem.is_empty() {
        let top_ovr = rem[0].max_ovr;
        let pick_idx = rem
            .iter()
            .position(|c| top_ovr - c.max_ovr <= 2 && !used_sub_lanes.contains(&c.primary_lane))
            .unwrap_or(0);
        let chosen = rem.remove(pick_idx);
        used_sub_lanes.push(chosen.primary_lane);
        out.push(chosen.id);
    }
    out
}

/// 若玩家在开赛前把名单删到 5/7 或 6/7 忘了补满，首场锁定时自动从最优名单补齐到 `cap`。
pub(crate) fn top_up_roster7_to_cap(cands: &[RosterCand], current: &[usize]) -> Vec<usize> {
    let cap = roster7_cap(cands);
    let valid_ids: HashSet<usize> = cands.iter().map(|c| c.id).collect();
    let formal_n = cands.iter().filter(|c| c.is_formal()).count();
    let mut out: Vec<usize> = current
        .iter()
        .copied()
        .filter(|id| {
            valid_ids.contains(id)
                && (formal_n < ROT_MIN_SQUAD
                    || cands
                        .iter()
                        .find(|c| c.id == *id)
                        .map_or(false, |c| c.is_formal()))
        })
        .collect();
    out.dedup();
    if out.len() > cap {
        out.truncate(cap);
    }
    if out.len() < cap {
        for id in default_roster7(cands) {
            if out.len() >= cap {
                break;
            }
            if !out.contains(&id) {
                out.push(id);
            }
        }
    }
    // 兜底确保能覆盖五路；若极端删改导致无法组成五路，回退默认最优 7 人。
    let selected_cands: Vec<RosterCand> = cands
        .iter()
        .filter(|c| out.contains(&c.id))
        .cloned()
        .collect();
    let team_has_formal_5 = has_formal_five_lane_cover(cands);
    if selected_cands.len() >= ROT_MIN_SQUAD
        && (best_five_lane_cover(&selected_cands).is_none()
            || (team_has_formal_5 && !has_formal_five_lane_cover(&selected_cands)))
    {
        return default_roster7(cands);
    }
    out
}

/// 纯逻辑：Home 面板点击某名队内选手切换入选/移出 7 人大名单。
pub(crate) fn decide_roster7_toggle(
    cands: &[RosterCand],
    current: &[usize],
    locked: bool,
    target_aid: usize,
) -> Result<Vec<usize>, &'static str> {
    if locked {
        return Err("本队首场年总比赛已开赛，7 人大名单已永久锁定");
    }
    let Some(target) = cands.iter().find(|c| c.id == target_aid) else {
        return Err("该选手不在本队当前一队名单中");
    };
    let cap = roster7_cap(cands);
    let formal_n = cands.iter().filter(|c| c.is_formal()).count();
    let team_has_formal_5 = has_formal_five_lane_cover(cands);
    let mut next: Vec<usize> = current.to_vec();
    if let Some(pos) = next.iter().position(|&id| id == target_aid) {
        if next.len() <= ROT_MIN_SQUAD {
            return Err("至少需保留 5 名选手；若只有 5 人请先选入其他人");
        }
        next.remove(pos);
        let sub_cands: Vec<RosterCand> = cands
            .iter()
            .filter(|c| next.contains(&c.id))
            .cloned()
            .collect();
        if best_five_lane_cover(&sub_cands).is_none()
            || (team_has_formal_5 && !has_formal_five_lane_cover(&sub_cands))
        {
            return Err("移出该选手后剩余名单不足以凑齐五路正式首发");
        }
        Ok(next)
    } else {
        if formal_n >= ROT_MIN_SQUAD && !target.is_formal() {
            return Err("凑数青训（能力 ≤ 56）不可选入年总正式大名单");
        }
        if next.len() >= cap {
            return Err("大名单人数已满（请先点击一名已入选队员移出，再点击新队员补入）");
        }
        next.push(target_aid);
        Ok(next)
    }
}

/// 单次全表扫描构建并跨 tick 缓存指定战队集合的一队选手快照（`PlayedCache.team_snaps`）。
///
/// 彻底消除旧版按队重复全扫 ~1500 名 `Athlete` 的性能瓶颈：
/// - 缓存命中时 **0 次 FFI 调用**；
/// - 缓存未命中时无论请求 1 支还是 16 支队伍，最多只扫 **1 遍** `Athlete` 表（`SeasonRollover` 与 `TransferCompleted` 自动清空）；
/// - 若某名 AI 第 8+ 替补当前已被压分暂存，自动从 `parked` 映射取回其原始五路能力，确保读档重入时候选评估完全无损。
pub(crate) fn ensure_team_snaps(
    ctx: &StableServerCtx<'_>,
    teams: &[usize],
    parked: &HashMap<usize, [i64; 5]>,
) -> HashMap<usize, TeamAthleteSnap> {
    let cached = lock_played().team_snaps.clone();
    let mut map = cached.unwrap_or_default();
    let missing: HashSet<usize> = teams
        .iter()
        .copied()
        .filter(|t| !map.contains_key(t))
        .collect();
    if missing.is_empty() {
        return map;
    }

    let mut starters_by_team: HashMap<usize, HashSet<usize>> =
        HashMap::with_capacity(missing.len());
    for &tid in &missing {
        let ls: HashSet<usize> = ctx
            .team_get_json(tid, "last_starting")
            .map(|j| parse_ids(&j).into_iter().collect())
            .unwrap_or_default();
        starters_by_team.insert(tid, ls);
        map.insert(tid, TeamAthleteSnap::default());
    }

    for aid in ctx.record_ids(RecordKindV1::Athlete) {
        let Some(tid) = ctx
            .record_get_json(RecordKindV1::Athlete, aid, "contract.InContract.team_id")
            .and_then(|s| s.trim().parse::<usize>().ok())
        else {
            continue;
        };
        if !missing.contains(&tid) {
            continue;
        }
        let acad = ctx
            .record_get_json(RecordKindV1::Athlete, aid, "academy_of")
            .unwrap_or_else(|| "null".to_string());
        if acad.trim() != "null" && !acad.trim().is_empty() {
            continue;
        }
        let Some(snap) = map.get_mut(&tid) else {
            continue;
        };
        snap.first_team_aids.push(aid);

        let ret = ctx
            .record_get_json(RecordKindV1::Athlete, aid, "retirement")
            .unwrap_or_default();
        if ret.contains("Retired") {
            continue;
        }
        let lanes = if let Some(&orig) = parked.get(&aid) {
            orig
        } else {
            [
                ctx.athlete_get_i64(aid, "stat.top").unwrap_or(0),
                ctx.athlete_get_i64(aid, "stat.jungle").unwrap_or(0),
                ctx.athlete_get_i64(aid, "stat.mid").unwrap_or(0),
                ctx.athlete_get_i64(aid, "stat.bottom").unwrap_or(0),
                ctx.athlete_get_i64(aid, "stat.support").unwrap_or(0),
            ]
        };
        let pref = starters_by_team
            .get(&tid)
            .map_or(false, |s| s.contains(&aid));
        snap.cands.push(RosterCand::from_lanes(aid, lanes, pref));
    }

    for &tid in &missing {
        if let Some(snap) = map.get_mut(&tid) {
            snap.cands
                .sort_by(|a, b| b.max_ovr.cmp(&a.max_ovr).then_with(|| a.id.cmp(&b.id)));
        }
    }
    lock_played().team_snaps = Some(map.clone());
    map
}

/// 采集某支战队当前的一队现役选手（排除二队青训营 `academy_of != null` 与已退役人员，O(1) 复用 `PlayedCache.team_snaps`）。
pub(crate) fn team_roster_cands(ctx: &StableServerCtx<'_>, tid: usize) -> Vec<RosterCand> {
    ensure_team_snaps(ctx, &[tid], &HashMap::new())
        .remove(&tid)
        .map(|s| s.cands)
        .unwrap_or_default()
}

/// 解析 `MatchReplay` 的 `blue_team` 或 `red_team` JSON 数组里的 5 个 `athlete_id`。
pub(crate) fn parse_replay_athlete_ids(team_arr_json: &str) -> Vec<usize> {
    const KEY: &str = "\"athlete_id\":";
    let mut out = Vec::with_capacity(5);
    let mut i = 0usize;
    while let Some(pos) = team_arr_json[i..].find(KEY) {
        let mut j = i + pos + KEY.len();
        while j < team_arr_json.len() && team_arr_json.as_bytes()[j].is_ascii_whitespace() {
            j += 1;
        }
        let start = j;
        while j < team_arr_json.len() && team_arr_json.as_bytes()[j].is_ascii_digit() {
            j += 1;
        }
        if j > start {
            if let Ok(aid) = team_arr_json[start..j].parse::<usize>() {
                if !out.contains(&aid) {
                    out.push(aid);
                }
            }
        }
        i = j;
    }
    out
}

/// 统计某场 `Match` 里队伍 `tid` 已经登场过的全部选手 ID 集合。
pub(crate) fn match_played_athletes_server(
    ctx: &StableServerCtx<'_>,
    mid: usize,
    tid: usize,
) -> HashSet<usize> {
    let mut set = HashSet::new();
    let Some(rj) = ctx.record_get_json(RecordKindV1::Match, mid, "replays") else {
        return set;
    };
    for rid in parse_ids(&rj) {
        let blue_tid = ctx
            .record_get_json(RecordKindV1::MatchReplay, rid, "blue_team_id")
            .and_then(|s| s.trim().parse::<usize>().ok());
        let red_tid = ctx
            .record_get_json(RecordKindV1::MatchReplay, rid, "red_team_id")
            .and_then(|s| s.trim().parse::<usize>().ok());
        let field = if blue_tid == Some(tid) {
            "blue_team"
        } else if red_tid == Some(tid) {
            "red_team"
        } else {
            continue;
        };
        if let Some(arr) = ctx.record_get_json(RecordKindV1::MatchReplay, rid, field) {
            for aid in parse_replay_athlete_ids(&arr) {
                set.insert(aid);
            }
        }
    }
    set
}

/// 某场 `Match` 的双方 `Normal` 队伍 ID。
pub(crate) fn match_normal_pair(ctx: &StableServerCtx<'_>, mid: usize) -> (Option<usize>, Option<usize>) {
    let parse_side = |field: &str| -> Option<usize> {
        let j = match_side(ctx, mid, field)?;
        let p = j.find("\"Normal\"")?;
        parse_ids(&j[p..]).first().copied()
    };
    (parse_side("team1"), parse_side("team2"))
}

pub(crate) struct ActiveAnnualCtx {
    pub(crate) season_id: usize,
    pub(crate) cid: Option<usize>,
    pub(crate) final16: Vec<usize>,
    pub(crate) direct8: Vec<usize>,
}

/// 解析本届活跃的年总上下文（一旦资格赛定稿写出 `qual_teams_{tag}` 即就绪，抽签后自动关联 `cid`）。
pub(crate) fn resolve_active_annual(ctx: &StableServerCtx<'_>) -> Option<ActiveAnnualCtx> {
    let cid = active_champions_keeper(ctx);
    if let Some((tag, f16)) = latest_finalized_qual_tag(ctx, cid) {
        let d8 = f16[..DIRECT_RANK_HI].to_vec();
        return Some(ActiveAnnualCtx {
            season_id: tag,
            cid,
            final16: f16,
            direct8: d8,
        });
    }
    // 兜底：若某份测试档没有跑资格赛但已有未完赛的 Champions 16 队容器，也能正常工作。
    let cid = cid?;
    let f16 = save_id_list(ctx, &format!("rot_f16_cid_{cid}"))
        .filter(|v| v.len() == FINAL_TEAMS)
        .or_else(|| {
            let sj = ctx.record_get_json(RecordKindV1::TournamentCompetition, cid, "team_seeds")?;
            let ks = json_num_keys(&sj);
            (ks.len() == FINAL_TEAMS).then_some(ks)
        })?;
    let d8 = save_id_list(ctx, &format!("rot_d8_cid_{cid}"))
        .filter(|v| v.len() == DIRECT_RANK_HI)
        .unwrap_or_else(|| f16[..DIRECT_RANK_HI].to_vec());
    Some(ActiveAnnualCtx {
        season_id: 1_000_000 + cid,
        cid: Some(cid),
        final16: f16,
        direct8: d8,
    })
}

pub(crate) fn accept_roster7_toggle(
    ctx: &mut StableServerCtx<'_>,
    sender_tid: usize,
    target_aid: usize,
) -> Result<usize, &'static str> {
    sync_annual_rotation_if_needed(ctx, false);
    let Some(ac) = resolve_active_annual(ctx) else {
        return Err("本届年总 16 强名单尚未定稿");
    };
    if !ac.final16.contains(&sender_tid) {
        return Err("本队未晋级本届年总，无需填报年总 7 人大名单");
    }
    let r7_key = format!("{ROT_R7_PREFIX}{}_{}", ac.season_id, sender_tid);
    let lock_key = format!("{ROT_LOCK_PREFIX}{}_{}", ac.season_id, sender_tid);
    let locked = ctx.save_get_string(&lock_key).as_deref() == Some("1");
    let cands = team_roster_cands(ctx, sender_tid);
    let cur = save_id_list(ctx, &r7_key).unwrap_or_else(|| default_roster7(&cands));
    let next = decide_roster7_toggle(&cands, &cur, locked, target_aid)?;
    let n = next.len();
    ctx.save_set_string(&r7_key, &join_csv_ids(&next));
    Ok(n)
}

pub(crate) fn accept_roster7_reset(
    ctx: &mut StableServerCtx<'_>,
    sender_tid: usize,
) -> Result<usize, &'static str> {
    sync_annual_rotation_if_needed(ctx, false);
    let Some(ac) = resolve_active_annual(ctx) else {
        return Err("本届年总 16 强名单尚未定稿");
    };
    if !ac.final16.contains(&sender_tid) {
        return Err("本队未晋级本届年总");
    }
    let lock_key = format!("{ROT_LOCK_PREFIX}{}_{}", ac.season_id, sender_tid);
    if ctx.save_get_string(&lock_key).as_deref() == Some("1") {
        return Err("本队首场年总比赛已开赛，7 人大名单已永久锁定");
    }
    let cands = team_roster_cands(ctx, sender_tid);
    let next = default_roster7(&cands);
    let n = next.len();
    let r7_key = format!("{ROT_R7_PREFIX}{}_{}", ac.season_id, sender_tid);
    ctx.save_set_string(&r7_key, &join_csv_ids(&next));
    Ok(n)
}

/// 解析快照字符串 `"aid:t,j,m,b,s;..."` 为映射表。
pub(crate) fn parse_parked_stats(raw: &str) -> HashMap<usize, [i64; 5]> {
    let mut map = HashMap::new();
    for entry in raw.split(';') {
        let entry = entry.trim();
        if entry.is_empty() {
            continue;
        }
        let Some((a_str, v_str)) = entry.split_once(':') else {
            continue;
        };
        let Ok(aid) = a_str.trim().parse::<usize>() else {
            continue;
        };
        let vals: Vec<i64> = v_str
            .split(',')
            .filter_map(|x| x.trim().parse::<i64>().ok())
            .collect();
        if vals.len() == 5 {
            map.insert(aid, [vals[0], vals[1], vals[2], vals[3], vals[4]]);
        }
    }
    map
}

pub(crate) fn serialize_parked_stats(map: &HashMap<usize, [i64; 5]>) -> String {
    let mut keys: Vec<usize> = map.keys().copied().collect();
    keys.sort_unstable();
    keys.into_iter()
        .map(|aid| {
            let v = map[&aid];
            format!("{aid}:{},{},{},{},{}", v[0], v[1], v[2], v[3], v[4])
        })
        .collect::<Vec<_>>()
        .join(";")
}

/// 还原所有曾因 AI 年总 7 人大名单锁定而暂存的替补分路值与轮换策略。
pub(crate) fn restore_all_ai_rotation(ctx: &mut StableServerCtx<'_>) {
    let keys = ctx.save_keys();
    let mut restored_stats = false;
    for k in &keys {
        if k.starts_with(ROT_PARK_PREFIX) {
            if let Some(raw) = ctx.save_get_string(k) {
                for (aid, v) in parse_parked_stats(&raw) {
                    for (idx, field) in [
                        "stat.top",
                        "stat.jungle",
                        "stat.mid",
                        "stat.bottom",
                        "stat.support",
                    ]
                    .iter()
                    .enumerate()
                    {
                        if ctx.athlete_get_i64(aid, field) == Some(1) {
                            ctx.athlete_set_i64(aid, field, v[idx]);
                            restored_stats = true;
                        }
                    }
                }
            }
            ctx.save_remove_key(k);
        } else if let Some(rest) = k.strip_prefix(ROT_POL_PREFIX) {
            if let Some((_, t_str)) = rest.rsplit_once('_') {
                if let Ok(tid) = t_str.parse::<usize>() {
                    if let Some(orig_json) = ctx.save_get_string(k) {
                        ctx.team_set_json(tid, "lineup_policy", &orig_json);
                    }
                }
            }
            ctx.save_remove_key(k);
        } else if k.starts_with(ROT_FATIGUE_PREFIX) {
            if let Some(raw) = ctx.save_get_string(k) {
                for aid in parse_ids(&raw) {
                    if ctx.athlete_get_i64(aid, "management.stamina").unwrap_or(90) < 75 {
                        ctx.athlete_set_i64(aid, "management.stamina", 90);
                    }
                }
            }
            ctx.save_remove_key(k);
        }
    }
    if restored_stats {
        lock_played().team_snaps = None;
    }
}

/// 事件驱动的年总 7 人大名单锁定、AI 直进 8 强大师轮换执行与 `kpl_rot_board` 面板一体化同步。
///
/// 严格仅在读档、年总写队、比赛完结（`MatchFinished`）、转会完结与玩家点击 Home 调整名单时触发，
/// **绝不挂载于 `before_management_tick` 每帧循环**：
/// - 1~11 月非年总活跃期命中 `rot_idle_cleaned` 直接 O(1) 返回；
/// - 12 月年总期间若年总自身场次进度指纹 `(season_id, cid, progress)` 未变（如同期挑战者杯完赛），直接 O(1) 返回；
/// - 真需同步时复用 `PlayedCache.team_snaps` 的一队选手缓存，零全表重复扫描、零冗余字段重序列化。
pub(crate) fn sync_annual_rotation_if_needed(ctx: &mut StableServerCtx<'_>, force: bool) {
    let Some(ac) = resolve_active_annual(ctx) else {
        let idle_ok = lock_played().rot_idle_cleaned;
        if !force && idle_ok {
            return;
        }
        if force || ctx.save_get_string(ROT_BOARD_KEY).as_deref() != Some("v1\tnone\n") {
            restore_all_ai_rotation(ctx);
            if ctx.save_get_string(ROT_BOARD_KEY).as_deref() != Some("v1\tnone\n") {
                ctx.save_set_string(ROT_BOARD_KEY, "v1\tnone\n");
            }
        }
        let mut p = lock_played();
        p.rot_idle_cleaned = true;
        p.rot_synced_sig = None;
        return;
    };

    let (mut gms, tms): (Vec<usize>, Vec<usize>) = match ac.cid {
        Some(cid) => {
            let g: Vec<usize> = ctx
                .record_get_json(RecordKindV1::TournamentCompetition, cid, "group_matches")
                .map(|j| parse_ids(&j))
                .unwrap_or_default()
                .into_iter()
                .filter(|&m| !match_date(ctx, m).starts_with("2099"))
                .collect();
            let t: Vec<usize> = ctx
                .record_get_json(
                    RecordKindV1::TournamentCompetition,
                    cid,
                    "tournament_matches",
                )
                .map(|j| parse_ids(&j))
                .unwrap_or_default()
                .into_iter()
                .filter(|&m| !match_date(ctx, m).starts_with("2099"))
                .collect();
            (g, t)
        }
        None => (Vec::new(), Vec::new()),
    };

    let played_cnt = gms
        .iter()
        .chain(tms.iter())
        .filter(|&&m| is_played(ctx, m))
        .count();
    let started_cnt = gms
        .iter()
        .chain(tms.iter())
        .filter(|&&m| is_played(ctx, m) || match_has_any_set(ctx, m))
        .count();
    let sig = (ac.season_id, ac.cid, played_cnt * 64 + started_cnt);
    let prev_sig = lock_played().rot_synced_sig;
    if !force && prev_sig == Some(sig) {
        return;
    }

    let park_key = format!("{ROT_PARK_PREFIX}{}", ac.season_id);
    let mut parked = ctx
        .save_get_string(&park_key)
        .map(|s| parse_parked_stats(&s))
        .unwrap_or_default();
    let snaps = ensure_team_snaps(ctx, &ac.final16, &parked);

    // 预提取年总至多 39 场比赛的双方队伍与完赛/开局状态，避免 16 队循环里重复查询 624 次。
    #[derive(Clone, Copy)]
    struct CupMatchMeta {
        mid: usize,
        a: Option<usize>,
        b: Option<usize>,
        is_group: bool,
        played: bool,
        started: bool,
    }
    let mut cup_meta: Vec<CupMatchMeta> = Vec::with_capacity(gms.len() + tms.len());
    for (&mid, is_group) in gms
        .iter()
        .map(|m| (m, true))
        .chain(tms.iter().map(|m| (m, false)))
    {
        let (a, b) = match_normal_pair(ctx, mid);
        let played = is_played(ctx, mid);
        let started = played || match_has_any_set(ctx, mid);
        cup_meta.push(CupMatchMeta {
            mid,
            a,
            b,
            is_group,
            played,
            started,
        });
    }

    // 1. 同步 16 强的 7 人大名单与首场开打锁定状态。
    let mut r7_by_team: HashMap<usize, Vec<usize>> = HashMap::with_capacity(ac.final16.len());
    let mut lock_by_team: HashMap<usize, bool> = HashMap::with_capacity(ac.final16.len());
    for &tid in &ac.final16 {
        let r7_key = format!("{ROT_R7_PREFIX}{}_{}", ac.season_id, tid);
        let lock_key = format!("{ROT_LOCK_PREFIX}{}_{}", ac.season_id, tid);
        let cands = snaps
            .get(&tid)
            .map(|s| s.cands.as_slice())
            .unwrap_or(&[]);
        let team_started = cup_meta
            .iter()
            .any(|m| (m.a == Some(tid) || m.b == Some(tid)) && m.started);
        let was_locked = ctx.save_get_string(&lock_key).as_deref() == Some("1");
        let mut cur = save_id_list(ctx, &r7_key).unwrap_or_default();
        if !cands.is_empty() {
            if cur.is_empty() {
                let init = default_roster7(cands);
                ctx.save_set_string(&r7_key, &join_csv_ids(&init));
                cur = init;
            } else if !was_locked {
                let valid_ids: HashSet<usize> = cands.iter().map(|c| c.id).collect();
                let cleaned: Vec<usize> = cur
                    .iter()
                    .copied()
                    .filter(|id| valid_ids.contains(id))
                    .collect();
                let next = if team_started || cleaned.len() < ROT_MIN_SQUAD {
                    top_up_roster7_to_cap(cands, &cleaned)
                } else {
                    cleaned
                };
                if next != cur {
                    ctx.save_set_string(&r7_key, &join_csv_ids(&next));
                }
                cur = next;
            }
        }
        let now_locked = if team_started && !was_locked {
            ctx.save_set_string(&lock_key, "1");
            true
        } else {
            was_locked
        };
        r7_by_team.insert(tid, cur);
        lock_by_team.insert(tid, now_locked);
    }

    // 2. AI 参赛队 7 人名单约束与 AI 直进 8 强小组赛自动轮换驱动（仅遍历各队已缓存的一队 ID，零全表扫描）。
    let player_tid = ctx.player_team_id(0);
    let d8_set: HashSet<usize> = ac.direct8.iter().copied().collect();
    let qual_final_ok = ac.season_id >= 1_000_000
        || ctx
            .save_get_string(&format!("{QUAL_SLOT_PREFIX}final_{}", ac.season_id))
            .as_deref()
            == Some("1");
    if ac.cid.is_some() && qual_final_ok && !cup_meta.is_empty() {
        let any_unplayed_cup = cup_meta.iter().any(|m| !m.played);
        if !any_unplayed_cup {
            restore_all_ai_rotation(ctx);
        } else {
            let mut parked_dirty = false;
            let fat_key = format!("{ROT_FATIGUE_PREFIX}{}", ac.season_id);
            let mut fatigued: HashSet<usize> = ctx
                .save_get_string(&fat_key)
                .map(|s| parse_ids(&s).into_iter().collect())
                .unwrap_or_default();
            let mut fat_dirty = false;

            for &tid in &ac.final16 {
                if Some(tid) == player_tid {
                    continue;
                }
                let Some(r7) = r7_by_team.get(&tid).filter(|v| !v.is_empty()) else {
                    continue;
                };
                let r7_set: HashSet<usize> = r7.iter().copied().collect();
                let has_unplayed_cup = cup_meta
                    .iter()
                    .any(|m| !m.played && (m.a == Some(tid) || m.b == Some(tid)));
                let has_unplayed_group = cup_meta
                    .iter()
                    .any(|m| m.is_group && !m.played && (m.a == Some(tid) || m.b == Some(tid)));
                let first_team_aids = snaps
                    .get(&tid)
                    .map(|s| s.first_team_aids.as_slice())
                    .unwrap_or(&[]);

                for &aid in first_team_aids {
                    if r7_set.contains(&aid) {
                        continue;
                    }
                    if has_unplayed_cup {
                        if !parked.contains_key(&aid) {
                            let cur_vals = [
                                ctx.athlete_get_i64(aid, "stat.top").unwrap_or(0),
                                ctx.athlete_get_i64(aid, "stat.jungle").unwrap_or(0),
                                ctx.athlete_get_i64(aid, "stat.mid").unwrap_or(0),
                                ctx.athlete_get_i64(aid, "stat.bottom").unwrap_or(0),
                                ctx.athlete_get_i64(aid, "stat.support").unwrap_or(0),
                            ];
                            if cur_vals.iter().any(|&v| v > 1) {
                                parked.insert(aid, cur_vals);
                                parked_dirty = true;
                            }
                        }
                        if parked.contains_key(&aid) {
                            for f in [
                                "stat.top",
                                "stat.jungle",
                                "stat.mid",
                                "stat.bottom",
                                "stat.support",
                            ] {
                                if ctx.athlete_get_i64(aid, f) != Some(1) {
                                    ctx.athlete_set_i64(aid, f, 1);
                                }
                            }
                        }
                    } else if let Some(orig) = parked.remove(&aid) {
                        for (idx, f) in [
                            "stat.top",
                            "stat.jungle",
                            "stat.mid",
                            "stat.bottom",
                            "stat.support",
                        ]
                        .iter()
                        .enumerate()
                        {
                            if ctx.athlete_get_i64(aid, f) != Some(orig[idx]) {
                                ctx.athlete_set_i64(aid, f, orig[idx]);
                            }
                        }
                        parked_dirty = true;
                    }
                }

                if d8_set.contains(&tid) {
                    let pol_key = format!("{ROT_POL_PREFIX}{}_{}", ac.season_id, tid);
                    if has_unplayed_group {
                        if ctx.save_get_string(&pol_key).is_none() {
                            if let Some(orig_pol) = ctx.team_get_json(tid, "lineup_policy") {
                                ctx.save_set_string(&pol_key, &orig_pol);
                            }
                        }
                        if ctx.team_get_string(tid, "lineup_policy").as_deref() != Some("Rotation")
                        {
                            ctx.team_set_string(tid, "lineup_policy", "Rotation");
                        }
                        let team_cands = snaps
                            .get(&tid)
                            .map(|s| s.cands.as_slice())
                            .unwrap_or(&[]);
                        for &sub_aid in r7.iter().skip(ROT_MIN_SQUAD) {
                            if ctx.athlete_get_i64(sub_aid, "management.stamina") != Some(100) {
                                let _ = ctx.athlete_set_i64(sub_aid, "management.stamina", 100);
                            }
                            if ctx.athlete_get_i64(sub_aid, "management.condition") != Some(100) {
                                let _ = ctx.athlete_set_i64(sub_aid, "management.condition", 100);
                            }
                            let best_lane = team_cands
                                .iter()
                                .find(|c| c.id == sub_aid)
                                .map(|c| c.primary_lane)
                                .unwrap_or_else(|| {
                                    let sub_lanes = [
                                        ctx.athlete_get_i64(sub_aid, "stat.top").unwrap_or(0),
                                        ctx.athlete_get_i64(sub_aid, "stat.jungle").unwrap_or(0),
                                        ctx.athlete_get_i64(sub_aid, "stat.mid").unwrap_or(0),
                                        ctx.athlete_get_i64(sub_aid, "stat.bottom").unwrap_or(0),
                                        ctx.athlete_get_i64(sub_aid, "stat.support").unwrap_or(0),
                                    ];
                                    (0..5).max_by_key(|&l| sub_lanes[l]).unwrap_or(0)
                                });
                            if let Some(&starter_aid) = r7.get(best_lane) {
                                if starter_aid != sub_aid {
                                    if ctx.athlete_get_i64(starter_aid, "management.stamina")
                                        != Some(46)
                                    {
                                        let _ = ctx.athlete_set_i64(
                                            starter_aid,
                                            "management.stamina",
                                            46,
                                        );
                                    }
                                    if fatigued.insert(starter_aid) {
                                        fat_dirty = true;
                                    }
                                }
                            }
                        }
                    } else if let Some(orig_pol) = ctx.save_get_string(&pol_key) {
                        ctx.team_set_json(tid, "lineup_policy", &orig_pol);
                        ctx.save_remove_key(&pol_key);
                        for &aid in r7 {
                            if fatigued.remove(&aid) {
                                if ctx
                                    .athlete_get_i64(aid, "management.stamina")
                                    .unwrap_or(90)
                                    < 75
                                {
                                    let _ = ctx.athlete_set_i64(aid, "management.stamina", 90);
                                }
                                fat_dirty = true;
                            }
                        }
                    }
                }
            }

            if parked_dirty {
                if parked.is_empty() {
                    ctx.save_remove_key(&park_key);
                } else {
                    ctx.save_set_string(&park_key, &serialize_parked_stats(&parked));
                }
            }
            if fat_dirty {
                if fatigued.is_empty() {
                    ctx.save_remove_key(&fat_key);
                } else {
                    let mut v: Vec<usize> = fatigued.into_iter().collect();
                    v.sort_unstable();
                    ctx.save_set_string(&fat_key, &join_csv_ids(&v));
                }
            }
        }
    }

    // 3. 同一趟构建并落盘 `kpl_rot_board`（供客户端只读，复用上面内存里的 snaps / r7_by_team / cup_meta）。
    let my_in_16 = player_tid.map_or(false, |t| ac.final16.contains(&t));
    let my_is_d8 = player_tid.map_or(false, |t| d8_set.contains(&t));
    let my_locked = player_tid
        .and_then(|t| lock_by_team.get(&t).copied())
        .unwrap_or(false);
    let my_cands: &[RosterCand] = player_tid
        .filter(|_| my_in_16)
        .and_then(|t| snaps.get(&t).map(|s| s.cands.as_slice()))
        .unwrap_or(&[]);
    let my_cap = if my_in_16 {
        roster7_cap(my_cands)
    } else {
        ROT_MAX_SQUAD
    };
    let my_tid_str = player_tid.map(|t| t.to_string()).unwrap_or_default();

    let mut out = format!(
        "v1\tready\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
        ac.season_id,
        ac.cid.map(|c| c as i64).unwrap_or(-1),
        my_tid_str,
        my_in_16 as u8,
        my_is_d8 as u8,
        my_locked as u8,
        my_cap,
    );
    out.push_str(&format!("D8\t{}\n", join_csv_ids(&ac.direct8)));
    out.push_str(&format!("F16\t{}\n", join_csv_ids(&ac.final16)));

    if let Some(cid) = ac.cid {
        if let Some(gj) = ctx.record_get_json(RecordKindV1::TournamentCompetition, cid, "groups") {
            if let Some(cg) = parse_cup_groups(&gj) {
                for (gi, g) in cg.iter().enumerate() {
                    out.push_str(&format!("G\t{gi}\t{}\n", join_csv_ids(g)));
                }
            }
        }
        gms.sort_by_key(|&m| match_date(ctx, m));
    }

    if let Some(ptid) = player_tid.filter(|_| my_in_16) {
        let my_r7: HashSet<usize> = r7_by_team
            .get(&ptid)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .collect();
        for c in my_cands.iter().take(12) {
            let aname = ctx
                .record_get_string(RecordKindV1::Athlete, c.id, "name")
                .unwrap_or_else(|| format!("#{}", c.id))
                .replace('\t', " ");
            out.push_str(&format!(
                "P\t{}\t{}\t{}\t{}\t{}\t{}\n",
                c.id,
                c.primary_lane,
                c.max_ovr,
                my_r7.contains(&c.id) as u8,
                (!c.is_formal()) as u8,
                aname,
            ));
        }
    }

    for &tid in &ac.final16 {
        let r7 = r7_by_team.get(&tid).cloned().unwrap_or_default();
        let locked = lock_by_team.get(&tid).copied().unwrap_or(false);
        let is_d8 = d8_set.contains(&tid);
        let r7_names: Vec<String> = r7
            .iter()
            .map(|&aid| {
                ctx.record_get_string(RecordKindV1::Athlete, aid, "name")
                    .unwrap_or_else(|| format!("#{aid}"))
                    .replace('\t', " ")
                    .replace(',', "·")
            })
            .collect();
        let mut badges = [String::from("-"), String::from("-"), String::from("-")];
        if is_d8 && !gms.is_empty() {
            let team_gms: Vec<usize> = gms
                .iter()
                .copied()
                .filter(|&m| {
                    cup_meta
                        .iter()
                        .any(|cm| cm.mid == m && (cm.a == Some(tid) || cm.b == Some(tid)))
                })
                .take(3)
                .collect();
            let need_n = r7.len();
            for (bi, &mid) in team_gms.iter().enumerate() {
                let played_set = match_played_athletes_server(ctx, mid, tid);
                let hit = r7.iter().filter(|id| played_set.contains(id)).count();
                if is_played(ctx, mid) {
                    if hit >= need_n && need_n > 0 {
                        badges[bi] = format!("{hit}/{need_n}✓");
                    } else {
                        badges[bi] = format!("{hit}/{need_n}!");
                    }
                } else if !played_set.is_empty() {
                    badges[bi] = format!("{hit}/{need_n}…");
                } else {
                    badges[bi] = String::from("待赛");
                }
            }
        }
        out.push_str(&format!(
            "T\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            tid,
            is_d8 as u8,
            locked as u8,
            join_csv_ids(&r7),
            r7_names.join(" / "),
            badges[0],
            badges[1],
            badges[2],
        ));
    }

    if ctx.save_get_string(ROT_BOARD_KEY).as_deref() != Some(out.as_str()) {
        ctx.save_set_string(ROT_BOARD_KEY, &out);
    }
    let mut p = lock_played();
    p.rot_idle_cleaned = false;
    p.rot_synced_sig = Some(sig);
}


/// 发布年总 7 人大名单与直进 8 强大师轮换看板 `kpl_rot_board`（供玩家 Home 名单调整后立即强制刷新）。
pub(crate) fn publish_rot_board(ctx: &mut StableServerCtx<'_>) {
    sync_annual_rotation_if_needed(ctx, true);
}

