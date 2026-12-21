use crate::*;

// ============================ 年总积分（年度总决赛资格积分） ============================
//
// 规则来源 `C:\Program Files\Netease\GameViewer\Download\KPL年总积分规则总结.md`（2026 版）：
//   年总积分 = 春季赛 + 挑战者杯 + 夏季赛；前 12 进年总，1-6 大师组、7-12 精英组。
// 积分按**名次区间**给（不是逐名）：3-4 同分、5-6 同分、7-8 同分、9-10 同分、11-12 同分。
// 挑战者杯只记前 6 名，且本 mod 的挑战者杯 = 大师赛（Masters），只有 8 队参与、其余 0 分。
//
// 用户 2026-11-24 拍板：**只算各赛区主联赛**（KR/CN/EU/NA/SA 五个一级联赛），
// 次级（Academy/K甲）不上榜。CN 用统一季后赛的 1-10 名。

/// 春季赛积分。名次 → 分；缺项 0 分。
pub(crate) const ANNUAL_SPRING: [i32; 12] = [100, 80, 60, 60, 40, 40, 20, 20, 10, 10, 5, 5];
/// 夏季赛积分（冠军最值钱）。
pub(crate) const ANNUAL_SUMMER: [i32; 12] = [120, 100, 80, 80, 50, 50, 30, 30, 20, 20, 10, 10];
/// 挑战者杯（大师赛）积分，只记前 6 名。
pub(crate) const ANNUAL_CUP: [i32; 6] = [85, 60, 40, 20, 10, 10];

/// 名次 → 积分（1 起算；越界得 0）。纯函数，便于单测。
pub(crate) fn annual_pts(table: &[i32], rank: usize) -> i32 {
    if rank == 0 {
        return 0;
    }
    table.get(rank - 1).copied().unwrap_or(0)
}

/// 从 8 个季后赛槽位的中段结果里取「胜者 / 败者」两队。
/// slot k 的两个队必须都已解析成真队且该场已 End，否则返回 None。
pub(crate) fn slot_winner_loser(
    ctx: &StableServerCtx<'_>,
    slots: &[usize],
    k: usize,
) -> Option<(usize, usize)> {
    let mid = *slots.get(k)?;
    let (w, _, _) = match_result(ctx, mid)?;
    let l = po_loser_of(ctx, mid)?;
    Some((w, l))
}

/// 纯逻辑：从季后赛每场 `(winner, loser)` 推出前 6 名（支持 0.8.0 种子双败 / 0.6.5 旧双败 / 单败淘汰）。
///
/// - **0.8.0 种子双败（`seeded == Some(true)`，默认 8 场）**：
///   `slot0/slot1` 为首轮单败（负者即第 5/6 名），`slot2/slot3` 为 1/2 名进场的胜者组 R2（负者掉败者组），
///   `slot4` 胜者组决赛，`slot5` 败者组 R1（负者第 4），`slot6` 败者组决赛（负者第 3），`slot7` 总决赛（胜 1 负 2）。
///   故前 6 名 = `[w7, l7, l6, l5, l0, l1]`。
/// - **0.6.5/0.7.0 旧双败（`seeded == Some(false)`，8 场）**：
///   `slot0=1v4`、`slot1=2v3`、`slot2=6vL0`、`slot3=5vL1`、`slot4=W0vW1`、`slot5=W2vW3`、`slot6=L4vW5`、`slot7=W4vW6`。
///   故前 6 名 = `[w7, l7, l6, l5, l2, l3]`。
///   注意两套拓扑的 5/6 槽位天然互斥（0.8.0 的 `l2/l3` 必定进败者组与前 4 重合；旧版的 `l0/l1` 必定进 `slot2/slot3`），
///   因此即使字段缺失也能无歧义自动识别。
/// - **单败淘汰制（`3 <= len < 8`，如 6 队单败 5 场）**：
///   传入按时间序排好的结果；末场胜者 = 第 1 名，末场负者 = 第 2 名，其余参赛队按最后出场序降序排列。
pub(crate) fn engine6_ranking_pure(
    results: &[(usize, usize)],
    seeded: Option<bool>,
) -> Option<Vec<usize>> {
    if results.is_empty() || results.iter().any(|&(w, l)| w == l) {
        return None;
    }
    let all_distinct = |v: &[usize]| -> bool {
        let mut seen = HashSet::with_capacity(v.len());
        v.iter().all(|t| seen.insert(*t))
    };
    if results.len() >= 8 {
        let (w7, l7) = results[7];
        let (_, l6) = results[6];
        let (_, l5) = results[5];
        let (_, l2) = results[2];
        let (_, l3) = results[3];
        let (_, l0) = results[0];
        let (_, l1) = results[1];
        let cand_seeded = vec![w7, l7, l6, l5, l0, l1];
        let cand_legacy = vec![w7, l7, l6, l5, l2, l3];
        let (first, second) = match seeded {
            Some(false) => (cand_legacy, cand_seeded),
            _ => (cand_seeded, cand_legacy),
        };
        if all_distinct(&first) {
            return Some(first);
        }
        if all_distinct(&second) {
            return Some(second);
        }
        return None;
    }
    // 单败淘汰制（如 6 队单败 5 场、4 队单败 3 场）：按淘汰轮次倒序定名次。
    if results.len() < 3 {
        return None;
    }
    let &(champ, runner_up) = results.last()?;
    let mut loss_cnt: HashMap<usize, u32> = HashMap::new();
    let mut elim_at: HashMap<usize, usize> = HashMap::new();
    let mut participants: HashSet<usize> = HashSet::new();
    for (ord, &(w, l)) in results.iter().enumerate() {
        participants.insert(w);
        participants.insert(l);
        *loss_cnt.entry(l).or_insert(0) += 1;
        elim_at.insert(l, ord);
    }
    if loss_cnt.get(&champ).copied().unwrap_or(0) != 0 {
        return None;
    }
    let mut others: Vec<(usize, usize)> = Vec::new();
    for &t in &participants {
        if t == champ || t == runner_up {
            continue;
        }
        others.push((*elim_at.get(&t)?, t));
    }
    others.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut out = Vec::with_capacity(participants.len());
    out.push(champ);
    out.push(runner_up);
    out.extend(others.into_iter().map(|(_, t)| t));
    if !all_distinct(&out) {
        return None;
    }
    Some(out)
}

/// 引擎原生联赛季后赛的最终名次（兼容 0.8.0 种子双败 / 0.6.5 旧双败 / 单败淘汰）。
pub(crate) fn engine6_ranking(
    ctx: &StableServerCtx<'_>,
    cid: usize,
    slots: &[usize],
) -> Option<Vec<usize>> {
    if slots.len() < 3 {
        return None;
    }
    let seeded = ctx
        .record_get_json(RecordKindV1::LeagueCompetition, cid, "seeded_double_elimination")
        .and_then(|s| match s.trim() {
            "true" => Some(true),
            "false" => Some(false),
            _ => None,
        });
    let ordered: Vec<usize> = if slots.len() >= 8 {
        slots.to_vec()
    } else {
        // 单败淘汰制按时间序排列，确保末场为总决赛、半决赛晚于首轮。
        let mut v = slots.to_vec();
        v.sort_by_key(|&m| (match_date(ctx, m), m));
        v
    };
    let mut res = Vec::with_capacity(ordered.len());
    for k in 0..ordered.len() {
        res.push(slot_winner_loser(ctx, &ordered, k)?);
    }
    engine6_ranking_pure(&res, seeded)
}

/// 大师赛（挑战者杯）最终名次 1..8（兼容 8 强双败 14 场 与 8 强单败 7 场）。
///
/// 双败淘汰（14 场）：冠军 0 负、其余 7 队恰好 2 负，按第 2 场失利时间倒序排；
/// 单败淘汰（7 场，`cup_rule = tournament`）：冠军 0 负、其余 7 队恰好 1 负，按失利时间倒序排。
pub(crate) fn masters_ranking(ctx: &StableServerCtx<'_>, cid: usize) -> Option<Vec<usize>> {
    let j = ctx.record_get_json(RecordKindV1::TournamentCompetition, cid, "tournament_matches")?;
    let mut mids = parse_ids(&j);
    if mids.len() < 7 {
        return None;
    }
    // 按「日期 + id」排出时间顺序（不依赖引擎数组顺序）。
    mids.sort_by_key(|&m| (match_date(ctx, m), m));

    let is_double = mids.len() >= 14;
    let elim_losses: u32 = if is_double { 2 } else { 1 };
    let mut loss_cnt: HashMap<usize, u32> = HashMap::new();
    let mut elim_at: HashMap<usize, usize> = HashMap::new(); // team -> 淘汰场序
    let mut participants: HashSet<usize> = HashSet::new();
    let mut final_winner = None;
    for (ord, &m) in mids.iter().enumerate() {
        let Some((w, _, _)) = match_result(ctx, m) else {
            return None; // 有未打完的淘汰赛 → 名次还不完整
        };
        let l = po_loser_of(ctx, m)?;
        if w == l {
            return None;
        }
        participants.insert(w);
        participants.insert(l);
        let c = loss_cnt.entry(l).or_insert(0);
        *c += 1;
        if *c == elim_losses {
            elim_at.insert(l, ord);
        }
        final_winner = Some(w);
    }
    let champ = final_winner?;

    if participants.len() != 8 {
        return None;
    }
    if loss_cnt.get(&champ).copied().unwrap_or(0) != 0 {
        return None;
    }
    let mut others: Vec<(usize, usize)> = Vec::new(); // (elim order, team)
    for &t in participants.iter() {
        if t == champ {
            continue;
        }
        if loss_cnt.get(&t).copied().unwrap_or(0) != elim_losses {
            return None;
        }
        others.push((*elim_at.get(&t)?, t));
    }
    if others.len() != 7 {
        return None;
    }
    others.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));

    let mut out = vec![champ];
    out.extend(others.into_iter().map(|(_, t)| t));
    Some(out)
}

/// 联赛容器所属年份（取容器内最早一场非 2099 常规赛日期的前 4 位 `YYYY`）。
pub(crate) fn comp_year(ctx: &StableServerCtx<'_>, cid: usize) -> Option<String> {
    let mids = comp_mids(ctx, cid)?;
    mids.iter()
        .filter_map(|&m| {
            let d = match_date(ctx, m);
            (d.len() >= 4 && !d.starts_with("2099")).then(|| d[..4].to_string())
        })
        .min()
}

/// 当前正在进行的赛季年份（优先取当前/最新 CN S 容器的比赛年份，退回全库最大年份）。
/// 用于隔离跨年容器：防止新一年春季刚打完时误把去年的夏季赛/去年大师赛算进今年年总榜。
pub(crate) fn current_season_year(ctx: &StableServerCtx<'_>) -> Option<String> {
    if let Some(c) = sab_comps(ctx).or_else(|| sab_comps_all(ctx)) {
        if let Some(y) = comp_year(ctx, c.s) {
            return Some(y);
        }
    }
    league_comp_ids(ctx)
        .into_iter()
        .filter(|&cid| comp_mids(ctx, cid).map_or(false, |m| m.len() >= 45))
        .filter_map(|cid| comp_year(ctx, cid))
        .max()
}

/// 资格赛 tag 对应的年份（从 `qual_day_{tag}` 取前 4 位 `YYYY`）。
pub(crate) fn qual_tag_year(ctx: &StableServerCtx<'_>, tag: usize) -> Option<String> {
    let d = ctx.save_get_string(&format!("{QUAL_SLOT_PREFIX}day_{}", tag))?;
    (d.len() >= 4 && !d.starts_with("2099")).then(|| d[..4].to_string())
}

/// 找某个联赛名 + 赛季类型的容器（限定当前年份，多个取 id 最大、且至少有 45 场常规赛）。
///
/// ⚠️ **不按 finalized 过滤**：CN 的春季 S 容器实测 `finalized=false`（mod 只强制
/// finalize A/B，S 交给引擎），按 finalized 过滤会把整个 CN 静默丢掉。是否「名次
/// 已经确定」改由下游的 `match_result` 判断（没打完自然取不到名次）。
pub(crate) fn find_comp(
    ctx: &StableServerCtx<'_>,
    name: &str,
    ty: &str,
    trace: &mut String,
) -> Option<usize> {
    let want_year = current_season_year(ctx);
    let mut best: Option<usize> = None;
    let mut candidates = String::new();
    for cid in league_comp_ids(ctx) {
        let Some(nm) = comp_league_name(ctx, cid) else {
            continue;
        };
        if nm != name {
            continue;
        }
        let cty = ctx
            .record_get_string(RecordKindV1::LeagueCompetition, cid, "league_type")
            .unwrap_or_else(|| "?".into());
        let n = comp_mids(ctx, cid).map(|m| m.len()).unwrap_or(0);
        let fin = is_finalized(ctx, cid);
        let cy = comp_year(ctx, cid);
        candidates.push_str(&format!(
            "    cid{cid} type={cty} year={} 场{n} fin={fin}\n",
            cy.as_deref().unwrap_or("?")
        ));
        if cty != ty || n < 45 {
            continue;
        }
        // 跨年隔离：当今年份与容器年份都可读且不一致时，绝不抓去年的夏季/春季容器冒充今年。
        if let (Some(ref wy), Some(ref y)) = (&want_year, &cy) {
            if y != wy {
                continue;
            }
        }
        best = Some(best.map_or(cid, |b: usize| b.max(cid)));
    }
    if best.is_none() {
        trace.push_str(&format!(
            "  {name}/{ty} 同名候选{}:\n{}",
            if candidates.is_empty() { "为空（comp_league_name 未反查到）" } else { "" },
            candidates
        ));
    }
    best
}

/// 一个赛区主联赛的最终名次；同时把每一步的结果写进 `trace`（诊断用）。
///   - CN（TACC）：统一季后赛 1-10 名，靠建赛时落盘的 `po_sids_*`/`po_aids_*`
///     + `final_ranking`（容器 playoffs 已被重排/清空，不能直接用）。
///   - 其他赛区：引擎原生 6 队双败，`engine6_ranking`。
///
/// 返回 None 时 `trace` 会写明卡在哪一步——「算不出来」和「算出来是空」必须能区分。
pub(crate) fn region_ranking(
    ctx: &StableServerCtx<'_>,
    league: &str,
    ty: &str,
    trace: &mut String,
) -> Option<Vec<usize>> {
    let cid = match find_comp(ctx, league, ty, trace) {
        Some(c) => c,
        None => {
            trace.push_str(&format!("{league}/{ty}: 未找到容器\n"));
            return None;
        }
    };
    if league == "TACC" {
        let Some(mids) = comp_mids(ctx, cid) else {
            trace.push_str(&format!("{league}/{ty}: cid{cid} 无 matches\n"));
            return None;
        };
        let Some(&tag) = mids.first() else {
            trace.push_str(&format!("{league}/{ty}: cid{cid} matches 为空\n"));
            return None;
        };
        let (Some(s_po), Some(a_po)) = (
            save_id_list(ctx, &format!("po_sids_{}", tag)),
            save_id_list(ctx, &format!("po_aids_{}", tag)),
        ) else {
            trace.push_str(&format!(
                "{league}/{ty}: cid{cid} tag{tag} 缺 po_sids/po_aids 存档键\n"
            ));
            return None;
        };
        if s_po.len() < 8 || a_po.len() < 8 {
            trace.push_str(&format!(
                "{league}/{ty}: cid{cid} tag{tag} 槽位不足 s={} a={}\n",
                s_po.len(),
                a_po.len()
            ));
            return None;
        }
        let mut po = Vec::with_capacity(16);
        for k in 0..8 {
            po.push(s_po[k]);
            po.push(a_po[k]);
        }
        let r = final_ranking(ctx, &po);
        trace.push_str(&format!(
            "{league}/{ty}: cid{cid} tag{tag} final_ranking={}\n",
            match &r {
                Some(v) => format!("{:?}", v),
                None => "None（有场次未 End 或队重复）".into(),
            }
        ));
        // CN 有 12 个名次：统一季后赛定 1-10，**11-12 名是 A5/A6**
        // （第二轮后淘汰、只排 11-12，没有排位赛）。官方积分表 11-12 名 5 分，
        // 少了这两队就少给 10 分。用建赛时落盘的 A 组快照取。
        if let Some(mut v) = r {
            let a_rank = save_id_list(ctx, &format!("po_a_{}", tag));
            match a_rank.as_deref() {
                Some(a) if a.len() >= 6 => {
                    v.push(a[4]);
                    v.push(a[5]);
                    trace.push_str(&format!(
                        "{league}/{ty}: 补 11-12 名 A5/A6 = {:?}\n",
                        [a[4], a[5]]
                    ));
                }
                _ => trace.push_str(&format!(
                    "{league}/{ty}: 11-12 名缺失（无 po_a_ 快照，官方该给 5 分）\n"
                )),
            }
            return Some(v);
        }
        return None;
    }
    let Some(slots) = comp_playoff_ids(ctx, cid) else {
        trace.push_str(&format!("{league}/{ty}: cid{cid} 无 playoffs\n"));
        return None;
    };
    let Some(mut r) = engine6_ranking(ctx, cid, &slots) else {
        trace.push_str(&format!(
            "{league}/{ty}: cid{cid} 槽{} engine6=None\n",
            slots.len()
        ));
        return None;
    };
    // 每个赛区 10 队，但季后赛只打 6 队 —— 官方积分表 7-8 名 20 分、9-10 名 10 分，
    // 剩下 4 队不能丢。按常规赛战绩（胜场 → set 差 → set 胜）排 7-10 名。
    // ⚠️ dump 里打印的 `#N` 只是记录顺序，不是名次；这里必须用 `standings_ranked`
    // （它已按战绩排序、且真队优先于挂名队）。
    let in_po: HashSet<usize> = r.iter().copied().collect();
    let rest: Vec<usize> = standings_ranked(ctx, cid)
        .iter()
        .map(|row| row.team)
        .filter(|t| !in_po.contains(t))
        .take(4)
        .collect();
    if rest.len() == 4 {
        r.extend(rest.iter().copied());
        trace.push_str(&format!(
            "{league}/{ty}: cid{cid} 槽{} engine6={:?} 补7-10={:?}\n",
            slots.len(),
            &r[..6],
            rest
        ));
    } else {
        trace.push_str(&format!(
            "{league}/{ty}: cid{cid} engine6={:?} 但只补到 {} 支 7-10 名\n",
            r,
            rest.len()
        ));
    }
    Some(r)
}

/// 主联赛列表（用户 2026-11-24 定：只算各赛区主联赛，次级 Academy/K甲 不上榜）。
pub(crate) const ANNUAL_PRIMARY_LEAGUES: [(&str, &str); 5] = [
    ("TACC", "CN"),
    ("TACK", "KR"),
    ("TACE", "EU"),
    ("TACA", "NA"),
    ("TACS", "SA"),
];

/// 年总积分榜的一行。
#[derive(Clone, Debug)]
pub(crate) struct AnnualRow {
    pub(crate) team: usize,
    pub(crate) region: &'static str,
    pub(crate) spring: i32,
    pub(crate) cup: i32,
    pub(crate) summer: i32,
}

impl AnnualRow {
    pub(crate) fn total(&self) -> i32 {
        self.spring + self.cup + self.summer
    }
}

// ============================ 年总资格赛（擂台赛）赛制 ============================
//
// 用户 2026-11-24 定：
//   积分 1-8 名  → 直进年总
//   积分 9-20 名 → 进资格赛（12 队）
//      9-14 = 大师组，15-20 = 精英组
//   擂台赛 = 跨组单循环 BO5（大师组只打精英组，同组不内战），两组分开计分
//      36 场：每个大师组队 × 每个精英组队（6×6），一场 1 分
//   名次：大师组前 4 + 精英组第 1 → 直进年总（5 队）
//        大师组 5-6 + 精英组 2-5 → 突围赛 BO7（6 队抢 3 个名额）
//        精英组第 6 → 淘汰
//   合计 8 + 5 + 3 = 16 队进年总，正好填满引擎年总容器的 4 组 × 4 队。
//   同分 BO1 定名次（用户 2026-11-24 追加）。
pub(crate) const QUALIFICATION: bool = true; // 资格赛总开关（出问题可关掉，不影响年总本身）

pub(crate) const QUAL_RANK_LO: usize = 9; // 资格赛起始名次（含）
pub(crate) const QUAL_RANK_HI: usize = 20; // 资格赛结束名次（含）
pub(crate) const DIRECT_RANK_HI: usize = 8; // 1..=8 直进
pub(crate) const MASTERS_SIZE: usize = 6; // 大师组队数
pub(crate) const ELITE_SIZE: usize = 6; // 精英组队数
pub(crate) const MASTERS_DIRECT: usize = 4; // 大师组前 4 直进
pub(crate) const FINAL_TEAMS: usize = 16; // 年总最终队数

/// 跨组单循环的配对：大师组 × 精英组，返回 (大师队, 精英队)。
///
/// **顺序是「轮」优先**：每 `elite.len()` 场构成一轮完美匹配（每个大师队、每个
/// 生成「大师组 × 精英组」跨组单循环配对。
///
/// 6×6 标准规模下拆成 4 块 3×3 分块单循环：
///   块 1: 前 3 大师 × 前 3 精英（3 轮 × 3 场）
///   块 2: 后 3 大师 × 后 3 精英（3 轮 × 3 场）
///   块 3: 前 3 大师 × 后 3 精英（3 轮 × 3 场）
///   块 4: 后 3 大师 × 前 3 精英（3 轮 × 3 场）
///
/// 为什么采用 3×3 分块顺序：数学上 6×6 跨组单循环在 12 天（3 场/天）内不存在
/// 全员 0 背靠背解（旧轮转法会让精英组 5 支队各背靠背一次）；按 4 块 3×3 配合
/// `qual_arena_schedule`（硬约束同队至少隔 1 天），恰好落在 13 天（第 7 天中段休赛日），
/// 大师组与精英组全部 12 支队均为 0 背靠背、每天最多 3 场。
pub(crate) fn qual_pairs(masters: &[usize], elite: &[usize]) -> Vec<(usize, usize)> {
    let n = elite.len();
    let mut out = Vec::with_capacity(masters.len() * n);
    if n == 0 || masters.is_empty() {
        return out;
    }
    if masters.len() == 6 && n == 6 {
        let m_halves = [&masters[0..3], &masters[3..6]];
        let e_halves = [&elite[0..3], &elite[3..6]];
        for (mh, eh) in [
            (m_halves[0], e_halves[0]),
            (m_halves[1], e_halves[1]),
            (m_halves[0], e_halves[1]),
            (m_halves[1], e_halves[0]),
        ] {
            for r in 0..3 {
                for i in 0..3 {
                    out.push((mh[i], eh[(i + r) % 3]));
                }
            }
        }
        return out;
    }
    for r in 0..n {
        for (i, &m) in masters.iter().enumerate() {
            out.push((m, elite[(i + r) % n]));
        }
    }
    out
}

/// 算全球年总积分榜（春 + 挑战者杯/大师赛 + 夏）。
///
/// 夏季赛没打完时 summer 全 0（没有最终名次就不给分），这是有意的：宁可显示
/// 「夏季待定」，也不拿常规赛积分榜冒充最终名次。
pub(crate) fn annual_table(ctx: &StableServerCtx<'_>, trace: &mut String) -> Vec<AnnualRow> {
    let mut rows: HashMap<usize, AnnualRow> = HashMap::new();
    let mut put = |t: usize, region: &'static str, kind: u8, pts: i32| {
        let e = rows.entry(t).or_insert(AnnualRow {
            team: t,
            region,
            spring: 0,
            cup: 0,
            summer: 0,
        });
        match kind {
            0 => e.spring += pts,
            1 => e.cup += pts,
            _ => e.summer += pts,
        }
    };

    // 春 + 夏：各主联赛名次。
    for (league, region) in ANNUAL_PRIMARY_LEAGUES {
        if let Some(rk) = region_ranking(ctx, league, "Spring", trace) {
            for (i, &t) in rk.iter().enumerate() {
                put(t, region, 0, annual_pts(&ANNUAL_SPRING, i + 1));
            }
        }
        if let Some(rk) = region_ranking(ctx, league, "Summer", trace) {
            for (i, &t) in rk.iter().enumerate() {
                put(t, region, 2, annual_pts(&ANNUAL_SUMMER, i + 1));
            }
        }
    }

    // 挑战者杯 = 大师赛，只前 6 名得分。
    match find_masters_comp(ctx) {
        None => trace.push_str("CUP: 未找到已 finalize 的 Masters 容器\n"),
        Some(cid) => match masters_ranking(ctx, cid) {
            Some(rk) => {
                trace.push_str(&format!("CUP: cid{cid} 名次={:?}\n", rk));
                for (i, &t) in rk.iter().enumerate() {
                    put(t, "CUP", 1, annual_pts(&ANNUAL_CUP, i + 1));
                }
            }
            None => trace.push_str(&format!("CUP: cid{cid} masters_ranking=None\n")),
        },
    }

    let mut out: Vec<AnnualRow> = rows.into_values().collect();
    // 排序：总分 → 春季 → 夏季（同分先比夏季赛名次，用夏季分近似）→ team id。
    out.sort_by(|a, b| {
        b.total()
            .cmp(&a.total())
            .then(b.summer.cmp(&a.summer))
            .then(b.spring.cmp(&a.spring))
            .then(a.team.cmp(&b.team))
    });
    out
}

/// 年总积分榜的存档键：服务端写、客户端面板读（客户端拿不到 record API）。
pub(crate) const ANNUAL_BOARD_KEY: &str = "kpl_annual_board";

/// 年总赛季划分（纯数据，不碰 ctx，便于单测）。
///
/// 输入 = 已排好序的年总积分榜（`annual_table` 的输出顺序）。
/// 输出 = 直进 / 大师组 / 精英组三段。榜不足 20 队时短的段就是空的，
/// 调用方（`qual_plan`）会因此放弃本届资格赛，而不是拿半张表硬凑。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct QualSplit {
    /// 1-8 名：直进年总。
    pub(crate) direct: Vec<usize>,
    /// 9-14 名：大师组。
    pub(crate) masters: Vec<usize>,
    /// 15-20 名：精英组。
    pub(crate) elite: Vec<usize>,
}

impl QualSplit {
    pub(crate) fn complete(&self) -> bool {
        self.direct.len() == DIRECT_RANK_HI
            && self.masters.len() == MASTERS_SIZE
            && self.elite.len() == ELITE_SIZE
    }
}

/// 按名次切三段。`teams` 必须是已排序、已去重的队伍 id（第 0 项 = 第 1 名）。
pub(crate) fn qual_split(teams: &[usize]) -> QualSplit {
    let take = |a: usize, b: usize| -> Vec<usize> {
        // b 是开区间，表不够长时自然截断（调用方用 complete() 判断完整性）。
        if teams.len() <= a {
            Vec::new()
        } else {
            teams[a..b.min(teams.len())].to_vec()
        }
    };
    QualSplit {
        direct: take(0, DIRECT_RANK_HI),
        masters: take(QUAL_RANK_LO - 1, QUAL_RANK_LO - 1 + MASTERS_SIZE),
        elite: take(QUAL_RANK_LO - 1 + MASTERS_SIZE, QUAL_RANK_HI),
    }
}

/// 擂台赛结果 → 三个名单（大师组前 4 / 精英组第 1 / 突围赛 6 队 / 淘汰 1 队）。
///
/// `masters_wins` / `elite_wins` 是与分组同序的胜场数。同分按 BO1 决定的名次
/// 由调用方先排好序再传进来 —— 这里只按位置切，不重新比较，避免两套排序。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct QualOutcome {
    /// 大师组前 4，直进年总。
    pub(crate) masters_direct: Vec<usize>,
    /// 精英组第 1，直进年总。
    pub(crate) elite_direct: usize,
    /// 突围赛 6 队：大师组 5-6 + 精英组 2-5。
    pub(crate) breaker: Vec<usize>,
    /// 精英组第 6，淘汰。
    pub(crate) eliminated: usize,
}

pub(crate) fn qual_outcome(masters_ranked: &[usize], elite_ranked: &[usize]) -> Option<QualOutcome> {
    if masters_ranked.len() != MASTERS_SIZE || elite_ranked.len() != ELITE_SIZE {
        return None;
    }
    Some(QualOutcome {
        masters_direct: masters_ranked[..MASTERS_DIRECT].to_vec(),
        elite_direct: elite_ranked[0],
        breaker: masters_ranked[MASTERS_DIRECT..]
            .iter()
            .chain(elite_ranked[1..ELITE_SIZE - 1].iter())
            .copied()
            .collect(),
        eliminated: elite_ranked[ELITE_SIZE - 1],
    })
}

/// 突围赛 3 场的配对方案。
///
/// `picks[i]` = 第 i 次选择（玩家/AI 挑的精英队）。`None` = 还没做选择。
/// 返回 `[Option<(大师队, 精英队)>; 3]`：`None` 的位置表示「这一步还没定」。
///
/// 三条不变量（`breaker_pairs_*` 测试钉死）：
///   ① 第 1 场 (S5, x)、第 2 场 (S6, y)；第 3 场 = 剩下两队。
///   ② 同一支队不会出现两次；大师队更不可能被选中（`avail` 只含精英）。
///   ③ 客户端发来的非法值（重复 / 不在候选里 / 选大师）一律当没选 —— 不信任输入。
pub(crate) fn breaker_pairs(
    seed5: usize,
    seed6: usize,
    elite_pickable: &[usize],
    picks: &[Option<usize>],
) -> [Option<(usize, usize)>; BREAKER_MATCHES] {
    let mut avail: Vec<usize> = elite_pickable.to_vec();
    let mut out: [Option<(usize, usize)>; BREAKER_MATCHES] = [None; BREAKER_MATCHES];
    for (i, &master) in [seed5, seed6].iter().enumerate() {
        let Some(raw) = picks.get(i).copied().flatten() else {
            return out; // 前面没选，后面不能越过
        };
        // 合法性：必须在候选里、且没被前面用掉。
        if !avail.contains(&raw) {
            return out;
        }
        out[i] = Some((master, raw));
        avail.retain(|&t| t != raw);
    }
    if out[0].is_some() && out[1].is_some() && avail.len() >= 2 {
        out[2] = Some((avail[0], avail[1]));
    }
    out
}

/// AI 代选：把还没做的选择按「名次优先」补齐（`elite_ranked` 是名次序）。
///
/// 只补 `None`。已经选过的（含非法值？）不动 —— 非法值由 `breaker_pairs` 统一
/// 判无效，这里不重复判断，免得两处口径不一致。
pub(crate) fn breaker_auto_picks(elite_ranked: &[usize], picks: &[Option<usize>]) -> Vec<Option<usize>> {
    let mut used: Vec<usize> = picks.iter().flatten().copied().collect();
    let mut avail: Vec<usize> = elite_ranked
        .iter()
        .copied()
        .filter(|t| !used.contains(t))
        .collect();
    let mut out: Vec<Option<usize>> = picks.iter().take(BREAKER_CHOICES).copied().collect();
    out.resize(BREAKER_CHOICES, None);
    for slot in out.iter_mut() {
        if slot.is_some() {
            continue;
        }
        if let Some(t) = avail.first().copied() {
            *slot = Some(t);
            used.push(t);
            avail.retain(|&x| x != t);
        }
    }
    out
}

// ============================ 突围赛面板：挑人按钮 ============================
//
// 客户端只知道「我是哪支队」（`ctx.player_team_id()`）和四块面板数据
// （`kpl_breaker_board` 的 `S`/`C`/`K` 行）。该显示哪几个按钮、点了发什么，
// 全由这两个纯函数决定；`po_redraw_breaker` 只负责把结果画上去。

/// 面板底部的挑人按钮（最多 4 个 = 可挑的精英队数）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PickButtons {
    /// 顶部提示（`#bchoose` 一行）。空串 = 这一行不显示。
    pub(crate) hint: String,
    /// 每格：(团队 id, 按钮文字)。空列表 = 4 个按钮全隐藏。
    pub(crate) slots: Vec<(usize, String)>,
}

/// 根据面板数据算按钮。纯函数，`mine` = 本玩家的 team id。
///
/// `mine_picks` = `K` 行（玩家亲手挑的，空 = 还能挑）；
/// `actual` = `A` 行（实际生效的对手，含代选，用来扣掉「已被占」的候选）。
///
/// 规则：
///   · 已经定稿（done）/ 还没布置（none）⇒ 没有按钮。
///   · 本玩家不是大师 5/6 ⇒ 没有按钮，提示「正在等 XX 挑」。
///   · 本玩家已经**亲手**挑过 ⇒ 没有按钮，提示已挑给谁。
///   · 另一支大师**亲手**挑走的队不出现在候选里（代选的那支可以被挤走）。
pub(crate) fn breaker_buttons(
    state: &str,
    seeds: Option<(usize, usize)>,
    pickable: &[usize],
    mine_picks: &[String],
    actual: &[String],
    mine: Option<usize>,
    name_of: impl Fn(usize) -> String,
) -> PickButtons {
    let none = PickButtons {
        hint: String::new(),
        slots: Vec::new(),
    };
    if state != "ready" {
        return none;
    }
    let (Some((s5, s6)), Some(mine)) = (seeds, mine) else {
        return none;
    };
    let my_slot = if mine == s5 {
        0usize
    } else if mine == s6 {
        1usize
    } else {
        return PickButtons {
            hint: format!(
                "你在等 {} 挑对手（大师 5 / 大师 6 有挑选权）。",
                name_of(s5)
            ),
            slots: Vec::new(),
        };
    };
    if mine_picks.get(my_slot).map_or(false, |s| !s.trim().is_empty()) {
        let who = mine_picks
            .get(my_slot)
            .and_then(|s| s.trim().parse::<usize>().ok())
            .map(|t| name_of(t))
            .unwrap_or_default();
        return PickButtons {
            hint: format!("你已挑了 {who}（挑过就不能再改）。"),
            slots: Vec::new(),
        };
    }
    // 另一支大师**亲手**挑走的队不能被抢；它若是代选，允许被挤走（服务端同口径）。
    let other = 1 - my_slot;
    let other_own = mine_picks.get(other).map_or(false, |s| !s.trim().is_empty());
    let blocked = if other_own {
        actual.get(other).and_then(|s| s.trim().parse::<usize>().ok())
    } else {
        None
    };
    let slots: Vec<(usize, String)> = pickable
        .iter()
        .copied()
        .filter(|t| Some(*t) != blocked)
        .take(4)
        .map(|t| (t, name_of(t)))
        .collect();
    let hint = if other_own && blocked.is_some() {
        format!(
            "点一下选对手（单败 BO7，选完不能改）。{} 已挑了 {}，那支队不能选。",
            name_of(if my_slot == 0 { s6 } else { s5 }),
            blocked.map(name_of).unwrap_or_default()
        )
    } else {
        "点一下选对手（单败 BO7，选完不能改）。".to_string()
    };
    PickButtons { hint, slots }
}

// ============================ 年总资格赛：借孤儿比赛落地 ============================
// 引擎的 mod API 没有「新建 Match」的槽位（`ServerVtableV1` 只有 record_get/set），
// 所以资格赛的 36 场必须从**2099 孤儿区**借 —— 和卡位赛（`maybe_cards`）同一招：
//   孤儿 Match → 改 team1/team2 → 改日期/BO → 挂进容器 → 打完再还回去。
//
// 挂进哪个容器：**不挂**。资格赛不是任何联赛/杯赛的一部分，把它塞进
// LeagueCompetition.matches 会让引擎把它当常规赛补打（45 场之外多出来的槽），
// 塞进 TournamentCompetition 又会被抽签/双败索引读到并 panic。
// 实测依据：卡位赛是挂进 `cids[0]`（S 容器）的，因为它是「第三轮分组前」的
// 插入赛；资格赛发生在赛季之后、年总之前，没有合适的既有容器。
// 所以这里**只改 Match 记录本身**（队伍/日期/BO），不修改任何容器的引用列表。
// 需要验证：引擎会不会把「既不在任何容器、日期又不在 2099」的 Match 当欠赛补打。
// 这正是 `heal_orphan_dates` 记录过的坑（过去日期会被当成欠赛），但那时日期是
// 2000-01-01（过去）。这里用未来日期，语义和正常赛程一致。
pub(crate) const QUAL_MATCHES_PER_DAY: i64 = 3; // 每天 3 场（用户 2026-11-24 定）
pub(crate) const QUAL_NEED_WIN: i64 = 3; // 擂台赛 BO5
pub(crate) const QUAL_SLOT_PREFIX: &str = "qual_";

// ============================ 突围赛（单败 BO7） ============================
//
// 官方规则（`KPL年总积分规则总结.md`）：「② 突围赛 单败 BO7（高排名可自选
// 对手）胜者取最后 3 个淘汰赛名额」。
//
// 用户 2026-11-25 定的打法（6 队 = 大师 5-6 + 精英 2-5，按名次排序）：
//   第 1 场  S5 挑一个精英队
//   第 2 场  S6 再从剩下的精英队里挑
//   第 3 场  剩下两个自动配对
// ⇒ 3 场 BO7，三个胜者进年总。
//
// 孤儿池实测 468 场（`count_orphan_matches`），借 3 场毫无压力。
pub(crate) const BREAKER_NEED_WIN: i64 = 4; // 单败 BO7（和卡位赛 `CARD_NEED_WIN` 同口径）
pub(crate) const BREAKER_MATCHES: usize = 3; // 3 场 ⇒ 3 个胜者
/// 参赛 6 队 = 大师组 5-6 名（2）+ 精英组 2-5 名（4）。
///
/// ⚠️ 别再写成 `MASTERS_SIZE * 2 - MASTERS_DIRECT + ELITE_SIZE - 3` 那种算术式：
/// 2026-11-27 我写过那一版，它算出来是 **11**，而 `qual_outcome` 的 `breaker`
/// 只有 6 个元素 ⇒ 判据恒假 ⇒ 突围赛永远不布置，且不报错（静默失效）。
pub(crate) const BREAKER_TEAMS: usize = (MASTERS_SIZE - MASTERS_DIRECT) + (ELITE_SIZE - 2);
pub(crate) const BREAKER_SLOT_PREFIX: &str = "brk_";
/// 需要玩家做选择的有 2 次（第 3 场自动配对）。
pub(crate) const BREAKER_CHOICES: usize = 2;

// ======================= 赛季末赛程（2026-11-25 定稿） =======================
//
// 用户要求：最差年份也必须**正好落在 12-31**，且节奏是
//   夏季总决赛 →(6天空档)→ 擂台赛 →(紧接)→ BO1 →(2天空档)→ 突围赛
//   →(1天)→ 抽签 →(11天长假)→ 小组赛 →(1天衔接)→ 淘汰赛 → 12-31
//
// 下面的天数**全部由实测反推**，不是估的：
//   - 擂台赛 36 场 ÷ 每天 3 场 = 12 天（`QUAL_MATCHES_PER_DAY`）
//   - 同分 BO1 最坏 30 场（两组各 6 队全同分 = C(6,2)×2）÷ 每天 3 场 = 10 天
//   - 突围赛 3 场 BO7 = 1 天
//   - 小组赛 24 场/容器：实测 5 月那届**每个容器每天恰好 3 场**（8 天 × 3 = 24，
//     无一例外）⇒ 24 ÷ 3 = 8 天，这是引擎的结构下限，压不动
//   - 淘汰赛 14 场/容器：实测**每个容器每天恰好 1 场**（14 天 × 1 = 14，
//     无一例外）。双败结构决定下一轮必须等上一轮出结果 ⇒ 14 天是硬下限
//
// 三个杯赛容器（年总 + 挑战者杯东/西）**同一天抽签、并行开打**，天数不叠加。
//
// 若把任何一个阶段的天数改小，最差年份就会跨年 ⇒ 必须同步减小对应空档。
#[allow(dead_code)]
pub(crate) const SEASON_TAIL_YEAR_END: &str = "-12-31";
/// 夏季总决赛之后、擂台赛之前的空档天数（用户：留一下空档）。
pub(crate) const TAIL_GAP_AFTER_SUMMER: i64 = 6;
/// 擂台赛天数（36 场 / 每天最多 3 场，含第 7 天中段休赛日 ⇒ 全员 12 队 0 背靠背）。
pub(crate) const TAIL_QUAL_DAYS: i64 = 13;
/// BO1 最坏场次对应的天数（30 场 / 每天 3 场）。
pub(crate) const TAIL_BO1_DAYS: i64 = 10;
/// BO1 之后、突围赛之前的空档（用户：要保留 2 天，给玩家看新闻/挑对手）。
pub(crate) const TAIL_GAP_AFTER_BO1: i64 = 2;
/// 突围赛天数（3 场 BO7）。
pub(crate) const TAIL_BREAKER_DAYS: i64 = 1;
/// 突围赛之后、抽签之前的空档。
pub(crate) const TAIL_GAP_AFTER_BREAKER: i64 = 1;
/// 抽签之后、小组赛之前的**长假**（原 11 天，匀 1 天给擂台赛消除精英组背靠背，最差年份仍正好 12-31 收官）。
pub(crate) const TAIL_GAP_AFTER_DRAW: i64 = 10;
/// 小组赛天数（24 场/容器，实测每天最多 3 场）。
pub(crate) const TAIL_GROUP_DAYS: i64 = 8;
/// 小组赛每天最多几场（`24 / 3 = 8` 天；改期时按这个密度铺，与引擎原排一致）。
pub(crate) const TAIL_GROUP_PER_DAY: usize = 3;
/// 小组赛与淘汰赛之间的衔接。
pub(crate) const TAIL_LINK_DAYS: i64 = 1;
/// 淘汰赛天数（14 场/容器，实测每天 1 场，双败依赖决定）。
pub(crate) const TAIL_KO_DAYS: i64 = 14;
/// 淘汰赛每天最多几场（双败轮次依赖 ⇒ 每天 1 场；`14 / 1 = 14` 天）。
///
/// 注意：引擎原排把 14 场比赛散在 25 个日历日里（有休息日）。改期时我们
/// **压成连续 14 天每天 1 场** —— 这正是 `TAIL_KO_DAYS=14` 的意思，而且
/// 「压缩赛程改 `Match.date` 就够」已在 2026-11-25 实测证实（`YearSchedule`
/// 只是大框架，实际按 `Match.date` 触发）。
pub(crate) const TAIL_KO_PER_DAY: usize = 1;


impl QualSplit {
    /// 资格赛 36 场的配对（大师组 × 精英组）。
    pub(crate) fn pairs(&self) -> Vec<(usize, usize)> {
        qual_pairs(&self.masters, &self.elite)
    }
}

/// 读回本季资格赛的进度。全部从存档键读，不重新推导 —— 因为配对一旦排下去，
/// 后续 tick 不能再依赖「年总积分榜当时的排序」（榜会随比赛变化）。
pub(crate) struct QualState {
    /// 起始日（`YYYY-MM-DD`）。
    pub(crate) start_day: String,
    /// 36 场的 Match id，顺序与 `pairs` 一致。
    pub(crate) mids: Vec<usize>,
    /// 36 个配对，摊平存成 pairs 列表。
    pub(crate) pairs: Vec<(usize, usize)>,
    pub(crate) masters: Vec<usize>,
    pub(crate) elite: Vec<usize>,
}

pub(crate) fn qual_state(ctx: &StableServerCtx<'_>, tag: usize) -> Option<QualState> {
    let ids = save_id_list(ctx, &format!("{QUAL_SLOT_PREFIX}mids_{}", tag))?;
    let pairs_raw = ctx.save_get_string(&format!("{QUAL_SLOT_PREFIX}pairs_{}", tag))?;
    let masters = save_id_list(ctx, &format!("{QUAL_SLOT_PREFIX}masters_{}", tag))?;
    let elite = save_id_list(ctx, &format!("{QUAL_SLOT_PREFIX}elite_{}", tag))?;
    let start_day = ctx.save_get_string(&format!("{QUAL_SLOT_PREFIX}day_{}", tag))?;
    let pairs: Vec<(usize, usize)> = pairs_raw
        .split(';')
        .filter_map(|p| {
            let mut it = p.split(',');
            Some((it.next()?.trim().parse().ok()?, it.next()?.trim().parse().ok()?))
        })
        .collect();
    if ids.len() != pairs.len() || pairs.is_empty() {
        return None;
    }
    Some(QualState {
        start_day,
        mids: ids,
        pairs,
        masters,
        elite,
    })
}

/// 把一串配对排成「第几天第几场」，**硬约束：同一天同一队最多打一场**。
///
/// 用户 2026-11-25 定：一天一个队只能打一场。旧版是按「第 i 场 → i/3 天」摊的，
/// 于是 11-01 一天里 Gen.G 连打 3 个 BO5（`qual_pairs` 大师组内序优先 + 3 场/天），
/// 其余 5 个大师队一场没打 —— 面板上看着像「只有 Gen.G 有分」。
///
/// 贪心：按传入顺序，把每对塞进**最早一个「两队那天都还没打、且没满 per_day」**的天。
/// 返回每对的 `(day, slot)`，slot 用于错开时刻。
pub(crate) fn qual_schedule(pairs: &[(usize, usize)], per_day: usize) -> Vec<(usize, usize)> {
    qual_schedule_with_fixed_gap(pairs, per_day, &vec![None; pairs.len()], false)
}

/// 擂台赛（BO5）专用排期：除「同一天同一队最多一场」外，额外禁止**连续两天背靠背**
/// （任意队伍相邻两场比赛至少间隔 1 个休赛日，即 `day_diff >= 2`）。
/// 配合 3×3 分块 `qual_pairs`，大师组 + 精英组全部 12 支队均为 0 背靠背，共 13 天。
pub(crate) fn qual_arena_schedule(pairs: &[(usize, usize)], per_day: usize) -> Vec<(usize, usize)> {
    qual_schedule_with_fixed_gap(pairs, per_day, &vec![None; pairs.len()], true)
}

/// 带固定占位与可选「禁背靠背」约束的排期器：`fixed[i] = Some((day, slot))` 的配对**不重排**，
/// 但它占的那天/那支队照样计入冲突判断。
pub(crate) fn qual_schedule_with_fixed_gap(
    pairs: &[(usize, usize)],
    per_day: usize,
    fixed: &[Option<(usize, usize)>],
    no_b2b: bool,
) -> Vec<(usize, usize)> {
    let mut per_day_pairs: Vec<Vec<(usize, usize)>> = Vec::new();
    let mut out: Vec<(usize, usize)> = vec![(0, 0); pairs.len()];
    let mut done = vec![false; pairs.len()];
    let ensure = |per_day_pairs: &mut Vec<Vec<(usize, usize)>>, d: usize| {
        while per_day_pairs.len() <= d {
            per_day_pairs.push(Vec::new());
        }
    };
    let day_has_team = |per_day_pairs: &[Vec<(usize, usize)>], d: usize, a: usize, b: usize| -> bool {
        per_day_pairs
            .get(d)
            .map_or(false, |day| day.iter().any(|&(x, y)| x == a || x == b || y == a || y == b))
    };
    // 先摆固定的。
    for (i, f) in fixed.iter().enumerate() {
        if let Some((day, slot)) = *f {
            ensure(&mut per_day_pairs, day);
            // 固定场的 slot 可能就是「那天第几场」，按场次数对齐，避免同 slot 重复。
            per_day_pairs[day].push(pairs[i]);
            out[i] = (day, slot);
            done[i] = true;
        }
    }
    for (i, &(a, b)) in pairs.iter().enumerate() {
        if done[i] {
            continue;
        }
        let mut d = 0usize;
        loop {
            ensure(&mut per_day_pairs, d);
            let busy_same = day_has_team(&per_day_pairs, d, a, b);
            let busy_adj = no_b2b
                && ((d > 0 && day_has_team(&per_day_pairs, d - 1, a, b))
                    || day_has_team(&per_day_pairs, d + 1, a, b));
            if !busy_same && !busy_adj && per_day_pairs[d].len() < per_day {
                let slot = per_day_pairs[d].len();
                per_day_pairs[d].push((a, b));
                out[i] = (d, slot);
                break;
            }
            d += 1;
        }
    }
    out
}

/// 第 `day` 天第 `slot` 场的日期时间串。
pub(crate) fn qual_date_at(start_day: &str, day: usize, slot: usize) -> String {
    let date = shift_day(start_day, day as i64);
    let hhmm = match slot {
        0 => "19:00:00",
        1 => "20:30:00",
        _ => "22:00:00",
    };
    format!("{date}T{hhmm}")
}

/// 布置一届资格赛：借 36 场孤儿 Match，改成跨组单循环，按每天 3 场排期。
///
/// 幂等：只在 `qual_setup_{tag}` 还没写过时动作。写过的标志只有**全部 36 场
/// 都成功落地**后才写 —— 中途失败（孤儿不够）就不写，下次重试。
pub(crate) fn setup_qualification(
    ctx: &mut StableServerCtx<'_>,
    tag: usize,
    split: &QualSplit,
    start_day: &str,
) -> bool {
    let pairs = split.pairs();
    if pairs.len() != MASTERS_SIZE * ELITE_SIZE {
        return false;
    }
    let mids = find_orphan_matches(ctx, pairs.len());
    if mids.len() != pairs.len() {
        return false; // 孤儿不够：放弃本届，不写标志，下次再试
    }
    // 排期按「一天一队一场 + 全员 0 背靠背」重排（大师组与精英组均至少隔 1 天，
    // 3×3 分块 `qual_pairs` 恰好占 13 天含第 7 天中段休赛日）。
    let slots = qual_arena_schedule(&pairs, QUAL_MATCHES_PER_DAY as usize);
    for (i, &(m, e)) in pairs.iter().enumerate() {
        let mid = mids[i];
        let (day, slot) = slots[i];
        let date = qual_date_at(start_day, day, slot);
        if !match_activate_custom(ctx, mid, m, e, QUAL_NEED_WIN, &date) {
            return false;
        }
    }
    let join = |v: &[usize]| {
        v.iter()
            .map(|x| x.to_string())
            .collect::<Vec<_>>()
            .join(",")
    };
    ctx.save_set_string(&format!("{QUAL_SLOT_PREFIX}mids_{}", tag), &join(&mids));
    ctx.save_set_string(
        &format!("{QUAL_SLOT_PREFIX}pairs_{}", tag),
        &pairs
            .iter()
            .map(|(a, b)| format!("{},{}", a, b))
            .collect::<Vec<_>>()
            .join(";"),
    );
    ctx.save_set_string(&format!("{QUAL_SLOT_PREFIX}masters_{}", tag), &join(&split.masters));
    ctx.save_set_string(&format!("{QUAL_SLOT_PREFIX}elite_{}", tag), &join(&split.elite));
    ctx.save_set_string(&format!("{QUAL_SLOT_PREFIX}day_{}", tag), start_day);
    ctx.save_set_string(&format!("{QUAL_SLOT_PREFIX}setup_{}", tag), "1");
    lock_tick().existing_qual_tags = None;
    true
}

/// 存档里**已经布置过**资格赛的那些 tag（按 setup 键反查）。
///
/// 为什么需要：`tag` 取的是「S 容器首个 Match id」，而容器会随赛季滚动/重分组
/// 重建、Match id 也会被引擎复用 —— 同一个擂台赛因此被布置了两次，实测存档里
/// 同时存在 `qual_setup_98` 和 `qual_setup_1355`，两套 36 场配对完全相同，
/// 引擎两批都照打（11-01 那天 Gen.G 连打 6 个 BO5）。
///
/// 所以布置前必须先看「这一届是不是已经有别的 tag 排过了」：有就沿用那个 tag，
/// 不再排第二套。
pub(crate) fn existing_qual_tags(ctx: &StableServerCtx<'_>) -> Vec<usize> {
    if let Some(v) = lock_tick().existing_qual_tags.clone() {
        return v;
    }
    let prefix = format!("{QUAL_SLOT_PREFIX}setup_");
    let mut v: Vec<usize> = ctx
        .save_keys()
        .iter()
        .filter_map(|k| k.strip_prefix(&prefix))
        .filter_map(|s| s.parse::<usize>().ok())
        .collect();
    v.sort();
    lock_tick().existing_qual_tags = Some(v.clone());
    v
}

/// 排期规则的版本号。改排期算法就 +1，老存档读档时会自动重排**未打**的场次。
///
/// 为什么需要：v1 是「第 i 场 → i/3 天」，按配对列表顺序摊 —— 而 v1 的配对是
/// 大师组内序优先，于是 11-01 一天里 Gen.G 连打 3 个 BO5。存档里那些 Match
/// 的日期已经写好了，光改代码不会重排（`qual_setup_{tag}` 还在，不会重新布置）。
pub(crate) const QUAL_SCHED_VER: &str = "3";

/// 老存档迁移：把本届资格赛按**新规则**重排一遍（配对顺序 + 日期都重排）。
///
/// 为什么要连配对顺序一起重排：v1 的配对是大师组内序优先（先把 m1 的 6 场排完），
/// 就算只改日期、用「一天一队一场」去摊，实测要 **14 天**，越过 `TAIL_QUAL_DAYS=12`
/// 撞上年总的抽签/小组赛窗口。改成按轮生成的配对才是 12 天。
///
/// 已打完的比赛不能动：它们已经产生了比分，改队伍或日期等于篡改战绩。
/// 所以迁移只在**一场都没打**时执行；已经开打的存档原样保留，并记一条诊断，
/// 让人知道为什么没重排（不敢悄悄假装修好了）。
pub(crate) fn migrate_qual_schedule(ctx: &mut StableServerCtx<'_>, tag: usize) -> String {
    let ver_key = format!("{QUAL_SLOT_PREFIX}schver_{}", tag);
    if ctx.save_get_string(&ver_key).as_deref() == Some(QUAL_SCHED_VER) {
        return String::new();
    }
    let Some(st) = qual_state(ctx, tag) else {
        return String::new();
    };
    let played = st.mids.iter().filter(|&&m| is_played(ctx, m)).count();
    if played > 0 {
        ctx.save_set_string(&ver_key, QUAL_SCHED_VER);
        return format!(
            "schver {QUAL_SCHED_VER}: 跳过（已有 {played} 场打完，改日期会篡改战绩）"
        );
    }
    // 一场没打 ⇒ 可以整体重排：按 3×3 分块生成配对，再按「一天一场 + 全员 0 背靠背」落日期。
    let pairs = qual_pairs(&st.masters, &st.elite);
    if pairs.len() != st.mids.len() {
        return format!("schver {QUAL_SCHED_VER}: 配对 {} 与场次 {} 不符，跳过", pairs.len(), st.mids.len());
    }
    let slots = qual_arena_schedule(&pairs, QUAL_MATCHES_PER_DAY as usize);
    let mut moved = 0usize;
    for (i, &mid) in st.mids.iter().enumerate() {
        let (a, b) = pairs[i];
        if match_team(ctx, mid, "team1") != Some(a) || match_team(ctx, mid, "team2") != Some(b) {
            set_match_teams(ctx, mid, a, b);
            moved += 1;
        }
        let (day, slot) = slots[i];
        let want = qual_date_at(&st.start_day, day, slot);
        if match_date(ctx, mid) != want {
            match_set_date(ctx, mid, &want);
        }
    }
    // 配对表也要跟着落盘，否则 `qual_records` 统计时用的还是旧顺序
    // （旧顺序的 pairs 与新顺序的 mids 错位 ⇒ 甲拿了乙的战绩）。
    ctx.save_set_string(
        &format!("{QUAL_SLOT_PREFIX}pairs_{}", tag),
        &pairs
            .iter()
            .map(|(a, b)| format!("{},{}", a, b))
            .collect::<Vec<_>>()
            .join(";"),
    );
    ctx.save_set_string(&ver_key, QUAL_SCHED_VER);
    format!("schver {QUAL_SCHED_VER}: 重排 {moved}/{} 对，天数 {}", pairs.len(), slots.iter().map(|&(d, _)| d).max().unwrap_or(0) + 1)
}

/// 把「同一年内重复布置」的多余资格赛还回 2099 孤儿区，并删掉它的存档键。
///
/// 跨年保护：只清理与 `keep` 同年的多余 tag，绝不误删历史年份已完赛的资格赛归档。
pub(crate) fn drop_duplicate_qual(ctx: &mut StableServerCtx<'_>, keep: usize) -> String {
    let keep_year = qual_tag_year(ctx, keep).or_else(|| current_season_year(ctx));
    let mut log = String::new();
    let mut removed_any = false;
    for tag in existing_qual_tags(ctx) {
        if tag == keep {
            continue;
        }
        if let (Some(ref ky), Some(ty)) = (&keep_year, qual_tag_year(ctx, tag)) {
            if &ty != ky {
                continue; // 历史年份归档，绝不误删
            }
        }
        let Some(ids) = save_id_list(ctx, &format!("{QUAL_SLOT_PREFIX}mids_{}", tag)) else {
            continue;
        };
        let mut freed = 0usize;
        let mut played = 0usize;
        for mid in &ids {
            if is_played(ctx, *mid) || match_has_any_set(ctx, *mid) {
                played += 1;
                continue;
            }
            park_unplayed_match(ctx, *mid);
            freed += 1;
        }
        for k in ["setup", "mids", "pairs", "masters", "elite", "day", "final", "teams"] {
            ctx.save_remove_key(&format!("{QUAL_SLOT_PREFIX}{k}_{}", tag));
        }
        removed_any = true;
        log.push_str(&format!("drop tag={tag} freed={freed} played={played}; "));
    }
    if removed_any {
        lock_tick().existing_qual_tags = None;
    }
    log
}

/// 擂台赛每队的战绩：胜场 + 小分（用于同分时先比净胜小局，最后才 BO1）。
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(crate) struct QualRec {
    pub(crate) team: usize,
    pub(crate) wins: i64,
    /// 负场（= 组内场次 - 胜场）。面板显示「胜-负」用，不参与排序。
    pub(crate) losses: i64,
    pub(crate) set_diff: i64,
    /// 小局胜/负（面板显示「X-Y」用）。排序仍只看 `set_diff`。
    pub(crate) set_win: i64,
    pub(crate) set_lose: i64,
}

/// 从 36 场结果统计两组战绩。`pairs[i] = (大师队, 精英队)`。
/// 返回 (大师组记录, 精英组记录)，组内顺序 = 传入的分组顺序（未排序）。
pub(crate) fn qual_records(
    masters: &[usize],
    elite: &[usize],
    pairs: &[(usize, usize)],
    results: &[Option<(usize, i64, i64)>],
) -> (Vec<QualRec>, Vec<QualRec>) {
    let mut mrec: Vec<QualRec> = masters
        .iter()
        .map(|&t| QualRec {
            team: t,
            ..Default::default()
        })
        .collect();
    let mut erec: Vec<QualRec> = elite
        .iter()
        .map(|&t| QualRec {
            team: t,
            ..Default::default()
        })
        .collect();
    for (i, &(m, e)) in pairs.iter().enumerate() {
        let Some(Some((winner, s1, s2))) = results.get(i) else {
            continue;
        };
        // 小分：站在**该队视角**的净胜局。s1 = team1 比分，team1 = 大师队。
        let (m_diff, e_diff) = (*s1 - *s2, *s2 - *s1);
        if let Some(r) = mrec.iter_mut().find(|r| r.team == m) {
            if *winner == m {
                r.wins += 1;
            } else {
                r.losses += 1;
            }
            r.set_diff += m_diff;
            r.set_win += *s1;
            r.set_lose += *s2;
        }
        if let Some(r) = erec.iter_mut().find(|r| r.team == e) {
            if *winner == e {
                r.wins += 1;
            } else {
                r.losses += 1;
            }
            r.set_diff += e_diff;
            r.set_win += *s2;
            r.set_lose += *s1;
        }
    }
    (mrec, erec)
}

/// 组内排序：大场积分（胜场）→ 小分（净胜小局）→ 队伍 id。
///
/// ⚠️ 最后一级「队伍 id」只是让排序**确定**（大场、小分都相同时不会随机跳），
/// 真正的同分名次靠之后的 BO1 决定（`qual_tiebreak_pairs`）。id 排序**不能**
/// 当作名次依据 —— 那等于按 id 大小排，玩家会觉得荒唐。
pub(crate) fn qual_sort(recs: &mut [QualRec]) {
    recs.sort_by(|a, b| {
        b.wins
            .cmp(&a.wins)
            .then(b.set_diff.cmp(&a.set_diff))
            .then(a.team.cmp(&b.team))
    });
}

/// 找出所有「**大场与小分都相同**」的相邻块，返回每块里的队伍（块长度 >= 2 才有歧义）。
///
/// 用户 2026-11-25 明确：排名先看大场积分，再看小分，**只有两者都相同才算同分**。
/// 所以这里必须**两个字段都比**，只比 `wins` 会把「同胜场但小分不同」的队也拉去
/// 打 BO1 —— 那些队的名次其实已经由小分定死了，加赛纯属多余。
///
/// 前提：调用方已按 `qual_sort` 排好（大场降序、小分降序），同分的队才相邻。
pub(crate) fn qual_tiebreak_blocks(recs: &[QualRec]) -> Vec<Vec<usize>> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < recs.len() {
        let mut j = i + 1;
        while j < recs.len()
            && recs[j].wins == recs[i].wins
            && recs[j].set_diff == recs[i].set_diff
        {
            j += 1;
        }
        if j - i >= 2 {
            out.push(recs[i..j].iter().map(|r| r.team).collect());
        }
        i = j;
    }
    out
}

/// 同分块内的两两配对（BO1）：返回所有必须打的 (a, b)。
/// 块内循环制 —— 每两队之间打一场，胜者记 1 分，再按 BO1 积分重排。
/// 这样 12 队规模下最坏是 6 队同分 = 15 场，可接受。
///
/// **顺序按「轮」组织（圆桌法 / circle method）**，不是字典序。
/// 因为下游 `qual_schedule` 要满足「一天一队一场」：一轮 = 完美匹配
/// （每个队恰好出场一次），6 队一轮 = 3 场 = 正好一天。
/// 字典序会产生 `(0,1),(0,2),(0,3)…` 这种队 0 连轴的序列，贪心排期会碎成
/// 13 天，超出 `TAIL_BO1_DAYS=10`（这条被 `worst_case_bo1_fits_before_breaker` 抓到）。
/// 圆桌法保证 5 轮 × 3 场 = 15 场 = 5 天/块，两块 10 天，正好卡住上限。
pub(crate) fn qual_tiebreak_pairs(block: &[usize]) -> Vec<(usize, usize)> {
    let n = block.len();
    if n < 2 {
        return Vec::new();
    }
    // 奇数队补一个轮空位，配对时跳过。
    let mut arr: Vec<Option<usize>> = block.iter().map(|&t| Some(t)).collect();
    if n % 2 == 1 {
        arr.push(None);
    }
    let m = arr.len();
    let mut out = Vec::new();
    // 固定第 0 位，其余顺时针轮转 —— 标准圆桌法，m-1 轮覆盖所有配对。
    for _ in 0..(m - 1) {
        for i in 0..(m / 2) {
            let a = arr[i];
            let b = arr[m - 1 - i];
            if let (Some(a), Some(b)) = (a, b) {
                out.push((a, b));
            }
        }
        // 轮转：arr[1..] 右移一位。
        let last = arr.pop().expect("非空");
        arr.insert(1, last);
    }
    out
}

/// 找 Champions（年总）这个 Tournament 的 id。
pub(crate) fn find_champions_tournament(ctx: &StableServerCtx<'_>) -> Option<usize> {
    let cached = lock_played().champions_tid;
    if let Some(res) = cached {
        return res;
    }
    let found = ctx
        .record_ids(RecordKindV1::Tournament)
        .into_iter()
        .find(|&tid| {
            ctx.record_get_string(RecordKindV1::Tournament, tid, "name").as_deref()
                == Some("Champions")
        });
    lock_played().champions_tid = Some(found);
    found
}

/// 年总容器的 id 列表（可能为空 = 还没抽签建容器）；单 tick 内缓存复用。
pub(crate) fn champions_comps(ctx: &StableServerCtx<'_>) -> Vec<usize> {
    if let Some(v) = lock_tick().champions_comps.clone() {
        return v;
    }
    let v = match find_champions_tournament(ctx) {
        Some(tid) => ctx
            .record_get_json(RecordKindV1::Tournament, tid, "competitions")
            .map(|j| parse_ids(&j))
            .unwrap_or_default(),
        None => Vec::new(),
    };
    lock_tick().champions_comps = Some(v.clone());
    v
}

/// 返回「本赛季/目标年份」的年总（Champions）容器集合，严格剔除历史年份已完赛的旧届容器。
///
/// ⚠️ 跨年致命坑：第二年起 `Tournament("Champions").competitions = [3, 7]`（3 是去年已完赛旧届，
/// 7 是今年新届）。若把整张列表直接喂给 `pick_champions_keeper`（取 `min()`），会把去年的 `3`
/// 选成 keeper，进而把今年唯一的年总 `7` 判成「多余容器」全扔进 2099 孤儿区！
/// 先按目标年份/未完赛筛选出当届容器，再在当届内部用 `pick_champions_keeper` 防引擎重复抽签。
pub(crate) fn current_season_champions_comps(
    ctx: &StableServerCtx<'_>,
    target_year: Option<&str>,
) -> Vec<usize> {
    let all = champions_comps(ctx);
    if all.is_empty() {
        return all;
    }
    let mut out = Vec::new();
    for &cid in &all {
        let fin = ctx
            .record_get_json(RecordKindV1::TournamentCompetition, cid, "finalized")
            .as_deref()
            == Some("true");
        let day = comp_first_day(ctx, cid);
        if let Some(wy) = target_year {
            match day {
                Some(ref d) => {
                    if d.starts_with(wy) {
                        out.push(cid);
                    }
                }
                None => {
                    if !fin {
                        out.push(cid);
                    }
                }
            }
        } else if !fin {
            out.push(cid);
        }
    }
    if out.is_empty() && target_year.is_none() {
        all
    } else {
        out
    }
}

/// 本季资格赛的主流程。
///
/// 生命周期（每个阶段都靠存档键做幂等）：
///   ① **等待**：年总积分榜还没定稿（夏季分全 0）→ 什么都不做。
///   ② **布置**：榜已定稿（有 20 队以上且总分非全 0）→ 切三段，借 36 场孤儿，
///      按每天 3 场排期，写 `qual_setup_{tag}`。
///   ③ **等待打完**：36 场里有未打的 → 什么都不做（引擎按日期自动排）。
///   ④ **统计 + BO1**：36 场打完 → 统计两组战绩 → 找出同分块 → 借孤儿打 BO1。
///   ⑤ **定稿**：BO1 也打完 → 算出 16 队名单，写 `qual_final_{tag}` + 推新闻。
///
/// `tag` = 本季 S 容器首场 match id（和卡位赛/季后赛同一套赛季标识）。
///
/// **触发时机（用户 2026-11-25 定）**：所有主联赛的**夏季总决赛都打完**才排。
///
/// ⚠️ 不能用 `finalized` 判。2026-11-25 实测存档：12 个夏季容器里 8 个
/// `finalized=false`，但它们的 8 个季后赛槽**全部打完**（末场 2026-10-25、
/// 未打 0 场）。本 mod 只强制 finalize CN 的 A/B，其余交给引擎，所以
/// `finalized` 对「打完了没有」既不可靠也不及时。
/// 判据改成「季后赛槽位里没有任何一场是未来的/未打的」。
/// `summer_finals_all_done` 的逐场明细，只给诊断文件用。
///
/// ⚠️ **必须读 `playoffs` 字段，不能读 `matches`。**
/// 2026-11-25 实测踩过：第一版用 `comp_mids`（= `matches` 字段 = 常规赛 45 场），
/// 于是「45 场常规赛打完了」被当成「总决赛打完了」—— 判据恒真，而用户明确说
/// 「今天总决赛还没打」。季后赛槽位在**另一个字段** `playoffs` 里。
pub(crate) fn summer_playoff_slots(ctx: &StableServerCtx<'_>, cid: usize) -> Option<Vec<usize>> {
    ctx.record_get_json(RecordKindV1::LeagueCompetition, cid, "playoffs")
        .map(|j| parse_ids(&j))
}

pub(crate) fn summer_finals_all_done(ctx: &StableServerCtx<'_>) -> bool {
    for (league, _region) in ANNUAL_PRIMARY_LEAGUES {
        let mut trace = String::new();
        let Some(cid) = find_comp(ctx, league, "Summer", &mut trace) else {
            // 容器都找不到 ⇒ 这个赛区还没到夏季，不能说「全打完了」。
            return false;
        };
        let Some(slots) = summer_playoff_slots(ctx, cid) else {
            return false;
        };
        if slots.is_empty() {
            return false;
        }
        for mid in slots {
            // 日期还是 2099 ⇒ 槽位未排；没跑完 ⇒ 决赛未定。
            if match_date(ctx, mid).starts_with("2099") || !is_played(ctx, mid) {
                return false;
            }
        }
    }
    true
}

/// `summer_finals_all_done` 的逐场明细，只给诊断文件用。
pub(crate) fn summer_finals_report(ctx: &StableServerCtx<'_>) -> String {
    let mut out = String::new();
    for (league, _region) in ANNUAL_PRIMARY_LEAGUES {
        let mut trace = String::new();
        let Some(cid) = find_comp(ctx, league, "Summer", &mut trace) else {
            out.push_str(&format!("  {league}: 找不到夏季容器\n"));
            continue;
        };
        let Some(slots) = summer_playoff_slots(ctx, cid) else {
            out.push_str(&format!("  {league}: cid{cid} 无 playoffs 字段\n"));
            continue;
        };
        let mut pending = Vec::new();
        for mid in &slots {
            let d = match_date(ctx, *mid);
            let played = is_played(ctx, *mid);
            if d.starts_with("2099") || !played {
                pending.push(format!("#{mid} {d} played={played}"));
            }
        }
        out.push_str(&format!(
            "  {league}: cid{cid} 槽位{} 未完成{} {:?}\n",
            slots.len(),
            pending.len(),
            pending
        ));
    }
    out
}

pub(crate) fn maybe_qualification(ctx: &mut StableServerCtx<'_>) {
    if !QUALIFICATION {
        return;
    }
    // 诊断用：记录每一步拦在哪。只在「布置没成」时写，成功布置就写 setup_ok=1。
    // 2026-11-25 实测：所有前置条件看着都满足、`qual_setup` 却不存在，
    // 没有这条日志就分不清是没被调用、还是被哪个判据挡回去了。

    let Some(c) = sab_comps(ctx).or_else(|| sab_comps_all(ctx)) else {
        ctx.save_set_string("kpl_diag_qual", "step=no_sab_comps");
        return;
    };
    let Some(s_mids) = comp_mids(ctx, c.s) else {
        ctx.save_set_string(
            "kpl_diag_qual",
            &format!("step=no_comp_mids s={} a={} b={}", c.s, c.a, c.b),
        );
        return;
    };
    if s_mids.is_empty() {
        ctx.save_set_string(
            "kpl_diag_qual",
            &format!("step=empty_s_mids s={}", c.s),
        );
        return;
    }
    // ⚠️ 同一年内已排过就沿用当年的 tag（防 Match id 变化导致同年排两套）；
    // 跨到新一年后绝不能沿用去年的旧 tag，必须按 `current_qual_tag` 取当年新 tag。
    let tag = current_qual_tag(ctx).unwrap_or(s_mids[0]);

    // ① **所有主联赛夏季总决赛打完**才排资格赛（用户 2026-11-25 定）。
    //
    // 旧判据是「夏季分算出来了（summer>0 的队 >= 3）」，那只在夏季**常规赛**
    // 结束时成立 —— 于是资格赛在总决赛前好几周就排了、新闻也跟着发。
    // 用户报的「资格赛名额 23 号就出来了」就是这个。
    if !summer_finals_all_done(ctx) {
        ctx.save_set_string(
            "kpl_diag_qual",
            &format!("step=summer_not_done tag={tag} s={}", c.s),
        );
        return;
    }
    let mut trace = String::new();
    let table = annual_table(ctx, &mut trace);
    if table.len() < QUAL_RANK_HI {
        ctx.save_set_string(
            "kpl_diag_qual",
            &format!("step=table_too_short len={} tag={tag}", table.len()),
        );
        return;
    }
    let teams: Vec<usize> = table.iter().map(|r| r.team).collect();
    let split = qual_split(&teams);
    if !split.complete() {
        ctx.save_set_string(
            "kpl_diag_qual",
            &format!(
                "step=split_incomplete tag={tag} table={} direct={} m={} e={}",
                table.len(),
                split.direct.len(),
                split.masters.len(),
                split.elite.len()
            ),
        );
        return;
    }

    let setup_key = format!("{QUAL_SLOT_PREFIX}setup_{}", tag);

    // 清理历史版本留下的**重复布置**（旧 tag 那一套）。必须排在布置之前：
    // 被释放的比赛会回到 2099 孤儿区，正好给本届用（实测孤儿池只剩 40 场，
    // 而要 36 场，余量很紧）。
    // 幂等：旧 tag 的键删掉后 `existing_qual_tags` 只剩 keep，第二次就什么都不做。
    let dropped = drop_duplicate_qual(ctx, tag);
    if !dropped.is_empty() {
        ctx.save_set_string("kpl_diag_qual_dedup", &dropped);
    }

    if ctx.save_get_string(&setup_key).is_none() {
        // ② 布置。起始日 = 年总容器里最早一场比赛的日期往前推，
        //    让资格赛在年总开打前结束。年总容器还没建时退化成「今天之后 3 天」。
        let start_day = qual_start_day(ctx);
        let ok = setup_qualification(ctx, tag, &split, &start_day);
        // 诊断：判据过了但没排出来，必须能看出卡在哪一步。
        // 2026-11-25 实测：所有前置条件都满足却 `qual_setup` 不存在，只能靠这条日志区分。
        let orphans = find_orphan_matches(ctx, MASTERS_SIZE * ELITE_SIZE).len();
        ctx.save_set_string(
            "kpl_diag_qual",
            &format!(
                "setup_ok={ok} start={start_day} table={} direct={} masters={} elite={} complete={} orphans={}/{}",
                table.len(),
                split.direct.len(),
                split.masters.len(),
                split.elite.len(),
                split.complete(),
                orphans,
                MASTERS_SIZE * ELITE_SIZE
            ),
        );
        if ok {
            // 新布置的场次已按新规则排好，直接记上版本，免得迁移再动一遍。
            ctx.save_set_string(&format!("{QUAL_SLOT_PREFIX}schver_{}", tag), QUAL_SCHED_VER);
            push_qual_scheduled_news(ctx, &split, &start_day);
        }
        return;
    }

    // ⑥ 老存档迁移：v1 的排期是「按配对列表顺序摊 3 场/天」，而 v1 的配对是
    //    大师组内序优先 ⇒ 一支队一天连打多场。场上已打的不能动，只重排未打的。
    let mig = migrate_qual_schedule(ctx, tag);
    if !mig.is_empty() {
        ctx.save_set_string("kpl_diag_qual_mig", &mig);
    }

    let Some(st) = qual_state(ctx, tag) else {
        return;
    };

    // ③ 原 36 场是否打完
    let results: Vec<Option<(usize, i64, i64)>> =
        st.mids.iter().map(|&m| match_result(ctx, m)).collect();
    if results.iter().any(|r| r.is_none()) {
        return;
    }

    // ④ 统计 + 同分 BO1
    let (mut mrec, mut erec) = qual_records(&st.masters, &st.elite, &st.pairs, &results);
    qual_sort(&mut mrec);
    qual_sort(&mut erec);
    let mb = qual_tiebreak_blocks(&mrec);
    let eb = qual_tiebreak_blocks(&erec);

    let tb_done_key = format!("{QUAL_SLOT_PREFIX}tb_done_{}", tag);
    if ctx.save_get_string(&tb_done_key).is_none() {
        // 需要 BO1 的块：先布置，等下一轮统计。
        let pairs_spec = format!("{QUAL_SLOT_PREFIX}tb_{}", tag);
        if ctx.save_get_string(&pairs_spec).is_none() {
            let mut need: Vec<(usize, usize)> = Vec::new();
            for b in mb.iter().chain(eb.iter()) {
                need.extend(qual_tiebreak_pairs(b));
            }
            if !need.is_empty() {
                let mids = find_orphan_matches(ctx, need.len());
                if mids.len() != need.len() {
                    return; // 孤儿不够：下次再试
                }
                // BO1：need_win = 1。
                //
                // 日期：从**擂台赛结束日次天**开始，每天 3 场（用户 2026-11-25 定）。
                // 旧版用 `qual_match_date(start_day, 36+i)` —— 那是「起始日 + 12 天」，
                // 而 12 天正好是擂台赛的固定长度。现在擂台赛长度由 `SeasonTail` 决定，
                // 所以从 `bo1_start` 起算，不再假设「36/3 = 12 天」。
                let bo1_start = SeasonTail::from_summer_final(&summer_final_day(ctx).unwrap_or_default())
                    .map(|t| t.bo1_start)
                    .unwrap_or_else(|| {
                        shift_day(&st.start_day, TAIL_QUAL_DAYS)
                    });
                // BO1 同样受「一天一队一场」约束 —— 旧版按 i/3 摊，同分块里的
                // 第一支队会一天连打多场。用同一套 `qual_schedule`。
                let slots = qual_schedule(&need, QUAL_MATCHES_PER_DAY as usize);
                for (i, &(a, b)) in need.iter().enumerate() {
                    let mid = mids[i];
                    let (day, slot) = slots[i];
                    let date = qual_date_at(&bo1_start, day, slot);
                    match_activate_custom(ctx, mid, a, b, 1, &date);
                }
                ctx.save_set_string(
                    &pairs_spec,
                    &need
                        .iter()
                        .map(|(a, b)| format!("{},{}", a, b))
                        .collect::<Vec<_>>()
                        .join(";"),
                );
                ctx.save_set_string(
                    &format!("{QUAL_SLOT_PREFIX}tbmids_{}", tag),
                    &mids
                        .iter()
                        .map(|x| x.to_string())
                        .collect::<Vec<_>>()
                        .join(","),
                );
            } else {
                ctx.save_set_string(&pairs_spec, ""); // 无同分，标记为「不需要」
            }
            return;
        }
        // 已布置 BO1：检查是否打完
        let spec = ctx.save_get_string(&pairs_spec).unwrap_or_default();
        if !spec.is_empty() {
            let Some(tbm) = save_id_list(ctx, &format!("{QUAL_SLOT_PREFIX}tbmids_{}", tag)) else {
                return;
            };
            let tb_res: Vec<Option<(usize, i64, i64)>> =
                tbm.iter().map(|&m| match_result(ctx, m)).collect();
            if tb_res.iter().any(|r| r.is_none()) {
                return; // BO1 还没打完
            }
            let tb_pairs: Vec<(usize, usize)> = spec
                .split(';')
                .filter_map(|p| {
                    let mut it = p.split(',');
                    Some((it.next()?.trim().parse().ok()?, it.next()?.trim().parse().ok()?))
                })
                .collect();
            apply_tiebreaks(
                &mut mrec,
                &mut erec,
                &mb,
                &eb,
                &tb_pairs,
                &tb_res,
            );
            qual_sort(&mut mrec);
            qual_sort(&mut erec);
        }
        ctx.save_set_string(&tb_done_key, "1");
    }

    // ⑤ 定稿
    let final_key = format!("{QUAL_SLOT_PREFIX}final_{}", tag);
    if ctx.save_get_string(&final_key).is_none() {
        let masters_ranked: Vec<usize> = mrec.iter().map(|r| r.team).collect();
        let elite_ranked: Vec<usize> = erec.iter().map(|r| r.team).collect();
        let Some(out) = qual_outcome(&masters_ranked, &elite_ranked) else {
            return;
        };
        // 16 队 = 直进 8 + 大师前 4 + 精英第 1 + 突围赛 3 个胜者。
        //
        // 突围赛是真打 BO7（规范见 `breaker_pairs`），不是「按名次取前 3」。
        // 它是一个独立的状态机（`maybe_breaker`）：布置 → 玩家挑对手 / 超时 AI 代选
        // → 等 3 场打完 → 拿胜者。这里只负责「还没打完就等，打完了才定稿」。
        let Some(winners) = breaker_winners(ctx, tag, &out) else {
            return; // 突围赛还没打完：下次再来
        };
        let mut final16: Vec<usize> = split.direct.clone();
        final16.extend(out.masters_direct.iter().copied());
        final16.push(out.elite_direct);
        final16.extend(winners.iter().copied());
        final16.truncate(FINAL_TEAMS);
        if final16.len() == FINAL_TEAMS {
            ctx.save_set_string(
                &format!("{QUAL_SLOT_PREFIX}teams_{}", tag),
                &final16
                    .iter()
                    .map(|x| x.to_string())
                    .collect::<Vec<_>>()
                    .join(","),
            );
            push_qual_final_news(ctx, &split, &out, &final16);
            ctx.save_set_string(&final_key, "1");
        }
    }
}

/// 突围赛的 3 个胜者。全部打完才返回 `Some`；否则推进状态机并返回 `None`。
///
/// 状态机全程靠存档键幂等，重复调用只是原地读键：
///   `brk_setup_{tag}`  已布置 3 场（存 mids / pairs）
///   `brk_pick{i}_{tag}` 第 i 次挑人（team id）。缺省 ⇒ 还没挑
///   `brk_done_{tag}`   3 场全打完，胜者已落盘
pub(crate) fn breaker_winners(
    ctx: &mut StableServerCtx<'_>,
    tag: usize,
    out: &QualOutcome,
) -> Option<Vec<usize>> {
    let done_key = format!("{BREAKER_SLOT_PREFIX}done_{}", tag);
    if let Some(s) = ctx.save_get_string(&done_key) {
        let v: Vec<usize> = s
            .split(',')
            .filter_map(|x| x.trim().parse().ok())
            .collect();
        return (v.len() == BREAKER_MATCHES).then_some(v);
    }

    // 参赛 6 队的名次序 = [大师5, 大师6, 精英2, 精英3, 精英4, 精英5]，
    // 正是 `qual_outcome` 里 `breaker` 的顺序。前两个是「有挑选权」的大师。
    if out.breaker.len() != BREAKER_TEAMS {
        return None;
    }
    let seed5 = out.breaker[0];
    let seed6 = out.breaker[1];
    // 可被挑的精英队 = 突围赛里的精英部分（精英 2-5），按名次序。
    let pickable: Vec<usize> = out.breaker[2..].to_vec();

    let setup_key = format!("{BREAKER_SLOT_PREFIX}setup_{}", tag);
    if ctx.save_get_string(&setup_key).is_none() {
        // 还没有任何选择 ⇒ 先问玩家（面板）。AI 也会把默认选择写好，
        // 玩家改了就对，不改就是「按名次自动挑」——语义一致，不需要超时分支。
        let picks: Vec<Option<usize>> = (0..BREAKER_CHOICES)
            .map(|i| {
                ctx.save_get_string(&format!("{BREAKER_SLOT_PREFIX}pick{i}_{}", tag))
                    .and_then(|s| s.trim().parse::<usize>().ok())
            })
            .collect();
        let picks = breaker_auto_picks(&pickable, &picks);
        let pairs = breaker_pairs(seed5, seed6, &pickable, &picks);
        let real: Vec<(usize, usize)> = pairs.iter().flatten().copied().collect();
        if real.len() != BREAKER_MATCHES {
            return None;
        }
        let mids = find_orphan_matches(ctx, BREAKER_MATCHES);
        if mids.len() != BREAKER_MATCHES {
            return None; // 孤儿不够（理论上不会，实测 468 场）
        }
        let day = breaker_day(ctx).unwrap_or_else(|| {
            SeasonTail::from_summer_final(&summer_final_day(ctx).unwrap_or_default())
                .map(|t| t.breaker_day)
                .unwrap_or_else(|| qual_start_day(ctx))
        });
        for (i, &(a, b)) in real.iter().enumerate() {
            let mid = mids[i];
            // 3 场同日、错开时刻（同一支队只会打其中一场，不冲突）。
            let date = qual_date_at(&day, 0, i);
            if !match_activate_custom(ctx, mid, a, b, BREAKER_NEED_WIN, &date) {
                return None;
            }
        }
        ctx.save_set_string(
            &format!("{BREAKER_SLOT_PREFIX}mids_{}", tag),
            &mids
                .iter()
                .map(|x| x.to_string())
                .collect::<Vec<_>>()
                .join(","),
        );
        ctx.save_set_string(
            &format!("{BREAKER_SLOT_PREFIX}pairs_{}", tag),
            &real
                .iter()
                .map(|(a, b)| format!("{},{}", a, b))
                .collect::<Vec<_>>()
                .join(";"),
        );
        // AI 代选也写进 `pick{i}` —— **但另存一个「玩家亲手挑过」标记 `own{i}`**。
        //
        // 2026-11-27 修两件事：
        //   ① 旧代码把代选写进 `pick{i}`，而 `decide_breaker_pick` 的门是
        //      「这道位已有值 ⇒ 已经挑过了 ⇒ 拒绝」。于是布置的同一刻就把
        //      两支大师的挑选权一次性用光 —— 面板显示「你已挑了 X（不能改）」，
        //      按钮永远出不来，玩家一次都挑不了，且没有报错。
        //   ② 但如果干脆「代选不落盘」，玩家只挑 S5 时 `breaker_pairs` 拿到的
        //      `picks` 缺 S6，会算出一条只有第 1 场的对阵，把另外两场**抹掉**。
        // 所以：`pick{i}` 保持完整（pairs 永远可重算），门槛换成 `own{i}`
        // —— 只有 `accept_breaker_pick`（玩家命令）会写 `own{i}`。
        for (i, p) in picks.iter().enumerate() {
            if let Some(t) = p {
                ctx.save_set_string(
                    &format!("{BREAKER_SLOT_PREFIX}pick{i}_{}", tag),
                    &t.to_string(),
                );
            }
        }
        ctx.save_set_string(&setup_key, "1");
        push_breaker_news(ctx, &real, seed5, seed6, &pickable);
        return None;
    }

    // 已布置：等 3 场全打完，取胜者。任何一场没打完就返回。
    let Some(mids) = save_id_list(ctx, &format!("{BREAKER_SLOT_PREFIX}mids_{}", tag)) else {
        return None;
    };
    let mut winners = Vec::with_capacity(BREAKER_MATCHES);
    for &mid in &mids {
        let Some((w, _, _)) = match_result(ctx, mid) else {
            return None;
        };
        winners.push(w);
    }
    ctx.save_set_string(
        &done_key,
        &winners
            .iter()
            .map(|x| x.to_string())
            .collect::<Vec<_>>()
            .join(","),
    );
    Some(winners)
}

/// 突围赛日（`SeasonTail` 正推；读不到夏季总决赛时退化成擂台赛起始日）。
pub(crate) fn breaker_day(ctx: &StableServerCtx<'_>) -> Option<String> {
    summer_final_day(ctx)
        .and_then(|d| SeasonTail::from_summer_final(&d))
        .map(|t| t.breaker_day)
}

/// 突围赛对阵新闻（含「谁挑了谁」，让玩家知道该改的还是已经定了）。
pub(crate) fn push_breaker_news(
    ctx: &mut StableServerCtx<'_>,
    pairs: &[(usize, usize)],
    seed5: usize,
    seed6: usize,
    pickable: &[usize],
) {
    let mut lines = String::from("年总突围赛（单败 BO7）\n\n");
    lines.push_str(&format!(
        "大师 5 {} 与大师 6 {} 有挑选权\n\n",
        team_name(ctx, seed5),
        team_name(ctx, seed6)
    ));
    for (i, &(a, b)) in pairs.iter().enumerate() {
        lines.push_str(&format!(
            "第 {} 场：{} vs {}\n",
            i + 1,
            team_name(ctx, a),
            team_name(ctx, b)
        ));
    }
    lines.push_str(&format!("\n可挑：{}\n", pickable
        .iter()
        .map(|&t| team_name(ctx, t))
        .collect::<Vec<_>>()
        .join(" / ")));
    lines.push_str("\n3 个胜者进年总。挑对手请在「综合赛制」面板突围赛页操作。");
    let body = lines;
    for tid in all_real_kpl_team_ids(ctx) {
        ctx.news_push(tid, "年总突围赛对阵", &body, "KPL");
    }
}

/// 资格赛（擂台赛）起始日。
///
/// **2026-11-25 改**：旧版是「年总容器最早一场往前推 13 天」。实测那个做法有两个
/// 硬伤：
///   ① 年总容器要到抽签日才建（实测 `Tournament 3: Champions competitions=[]`），
///      抽签前恒空 ⇒ 必然退化成「本季最后一场 +1」，和真实节奏无关；
///   ② 就算容器存在，它给的也是**年总的**日期，而资格赛必须排在年总之前 ——
///      靠「往前推 13 天」去碰，一旦年总被引擎改期就对不上。
///
/// 现在改成**从夏季总决赛日期正推**（`SeasonTail`）：那个日期是实测可读的
/// （`LeagueCompetition.playoffs` 的最后一个槽位），而且资格赛本来就该紧接着它。
pub(crate) fn qual_start_day(ctx: &StableServerCtx<'_>) -> String {
    if let Some(d) = summer_final_day(ctx) {
        if let Some(t) = SeasonTail::from_summer_final(&d) {
            return t.qual_start;
        }
    }
    // 夏季总决赛读不到（容器未建/未打完）⇒ 退化成「本季最后一场已打比赛 + 空档」。
    let gap = TAIL_GAP_AFTER_SUMMER + 1;
    let Some(c) = sab_comps(ctx).or_else(|| sab_comps_all(ctx)) else {
        return "2026-11-01".to_string();
    };
    let mut mids: Vec<Vec<usize>> = Vec::new();
    for cid in [c.s, c.a, c.b] {
        if let Some(v) = comp_mids(ctx, cid) {
            mids.push(v);
        }
    }
    match latest_played_day(ctx, &mids, 45) {
        Some(d) => shift_day(&d, gap),
        None => "2026-11-01".to_string(),
    }
}

/// 各赛区夏季总决赛的**最晚**日期（`LeagueCompetition.playoffs` 最后一个槽位）。
///
/// 用最晚而不是最早：资格赛要等**所有**赛区都打完才能排（`summer_finals_all_done`
/// 同口径），所以起点必须晚于最后一个赛区的总决赛。
///
/// ⚠️ **必须读 `playoffs`，不能读 `matches`** —— `matches` 是常规赛 45 场，
/// 2026-11-25 实测踩过（判据恒真，见 `summer_playoff_slots`）。
pub(crate) fn summer_final_day(ctx: &StableServerCtx<'_>) -> Option<String> {
    let mut latest: Option<String> = None;
    for (league, _region) in ANNUAL_PRIMARY_LEAGUES {
        let mut trace = String::new();
        let cid = find_comp(ctx, league, "Summer", &mut trace)?;
        let slots = summer_playoff_slots(ctx, cid)?;
        let last = *slots.last()?;
        let d = match_date(ctx, last);
        if d.is_empty() || d.starts_with("2099") {
            return None;
        }
        let day = d.get(..10)?.to_string();
        if latest.as_ref().map_or(true, |e| day > *e) {
            latest = Some(day);
        }
    }
    latest
}

/// 秋季三杯（年总 + 同期两个挑战者杯）整体改期。
///
/// **只改比赛日期，不重排配对**：引擎已经排好的秋季三杯小组赛「每天 3 场、
/// 6 支不同队」、淘汰赛「每天 1 场」，逐日拆队实测无重复；所以只要把每场/每条
/// 日程**按块内第几天整体平移**，就天然保持「每队每天最多一场」。
///
/// 三处都改：
///   ① 三个 `TournamentCompetition` 的 `group_matches` / `tournament_matches`
///      每场 Match 的 `date`（这是实际触发赛程的字段）；
///   ② YearSchedule 里「夏季总决赛之后」那批 `TournamentGroupMatch` /
///      `TournamentMatch` 事件的日期（大框架，按日期块精确隔离秋季三杯）；
///   ③ 两个带 `ty` 的抽查事件：`DrawingTournamentGroup{Champions}` → 分组抽签日、
///      `DrawingTournament{Champions}` → 淘汰赛抽签日。
///
/// **幂等**：本季写 `autumn_fix_{tag}`（`done` 或 `skip`）后不再重复。`skip` 只在
/// 「三个容器里已有比赛打完 / 已 finalized」时写 —— 那是改期会篡改战绩的硬边界。
/// 赛季初容器建出来但一场没打时直接改，新档当年就生效（用户 2026-11-28 定）。
pub(crate) fn maybe_fix_autumn_cups(ctx: &mut StableServerCtx<'_>) {
    if !FIX_AUTUMN_CUPS {
        return;
    }
    // 本季 tag：和资格赛同一套赛季标识（S 容器首场 match id，排过就沿用）。
    let Some(c) = sab_comps(ctx).or_else(|| sab_comps_all(ctx)) else {
        return;
    };
    let Some(s_mids) = comp_mids(ctx, c.s) else {
        return;
    };
    if s_mids.is_empty() {
        return;
    }
    // tag 直接用 S 容器首场 id：它只用于幂等键，跨季容器重建时自然换新键。
    // 不用 `existing_qual_tags().first()` —— 那个取到的是**历史最老**的赛季键，
    // 累积多季后会指到旧赛季，导致本赛季永远被跳过。
    let tag = s_mids[0];
    let tc_ids = tour_comp_ids(ctx);
    let checked_hit = lock_played()
        .autumn_checked
        .as_ref()
        .map_or(false, |(t, ids)| *t == tag && *ids == tc_ids);
    if checked_hit {
        return;
    }
    let key = format!("{AUTUMN_FIX_PREFIX}{}", tag);
    // 布局版本变了 ⇒ 即使本季已写过 done 也要再排一次（只动未打的场次）。
    if !autumn_should_run(
        ctx.save_get_string(&key).as_deref(),
        ctx.save_get_string(AUTUMN_FIX_VER_KEY).as_deref(),
        AUTUMN_FIX_LAYOUT_VER,
    ) {
        lock_played().autumn_checked = Some((tag, tc_ids));
        return;
    }

    // 目标日：由夏季总决赛正推（`SeasonTail`）。读不到就下次再来。
    let Some(summer_final) = summer_final_day(ctx) else {
        // 仅在当前确实还是春季时缓存短路（夏季开季前无需每 tick 重扫）；
        // 若已进入夏季但季后赛日期尚未落地，绝不短路，等日期就绪立刻推进。
        let is_spring = ctx
            .record_get_string(RecordKindV1::LeagueCompetition, c.s, "league_type")
            .as_deref()
            == Some("Spring");
        if is_spring {
            lock_played().autumn_checked = Some((tag, tc_ids));
        }
        return;
    };
    let Some(tail) = SeasonTail::from_summer_final(&summer_final) else {
        return;
    };

    // 找齐三个秋季杯赛容器：Champions=[3] 类、Challengers E/W 的**本次** cid。
    // 只用 `Tournament.competitions` 里「日期落在夏季总决赛之后」的那些 cid。
    let Some(autumn) = autumn_cup_comps(ctx, &summer_final) else {
        // 容器还没建（引擎还没抽签）：**不能写 skip**，但当前 `tc_ids` 没新增容器前无需每 tick 重扫。
        lock_played().autumn_checked = Some((tag, tc_ids));
        return;
    };

    // 今年放过：只要有一个容器已经有比赛打完（或整届 finalized），就不动。
    let mut any_played = false;
    for &cid in &autumn {
        if let Some(j) = ctx.record_get_json(
            RecordKindV1::TournamentCompetition,
            cid,
            "finalized",
        ) {
            if j.trim() == "true" {
                any_played = true;
            }
        }
        for field in ["group_matches", "tournament_matches"] {
            if let Some(mj) =
                ctx.record_get_json(RecordKindV1::TournamentCompetition, cid, field)
            {
                if parse_ids(&mj).iter().any(|&m| is_played(ctx, m)) {
                    any_played = true;
                }
            }
        }
    }
    // 唯一的跳过判据：已经有比赛打完 / 整届 finalized ⇒ 绝不改期（改了就篡改战绩）。
    //
    // 这是**唯一**该跳的情况（用户 2026-11-28 定「所有新开的档都要生效」）：
    // 新档赛季初容器刚建出来、一场没打 ⇒ 直接改期。
    //
    // 注意：这里**不能**用「引擎排期早于目标日」当判据 —— 引擎每年都把秋季杯赛
    // 排在 11 月，那样第二季起也会被永远跳过。
    if any_played {
        ctx.save_set_string(&key, "skip");
        // 版本也记上，否则每个 tick 都会因为「版本不符」重新走进来判断一次。
        ctx.save_set_string(AUTUMN_FIX_VER_KEY, AUTUMN_FIX_LAYOUT_VER);
        ctx.save_set_string(
            "kpl_diag_autumn",
            &format!("tag={tag} 已有比赛打完/已finalize ⇒ skip"),
        );
        return;
    }

    // ---- ① 三个容器的 Match.date ----
    //
    // ⚠️ 只排**当年年总保留容器**（`current_season_champions_comps` + `pick_champions_keeper`）
    // + 两个挑战者杯。绝不能混入去年的旧年总容器（否则 `min()` 会选中去年、跳过今年）。
    let sf_year = summer_final.get(..4);
    let all_champ: HashSet<usize> = champions_comps(ctx).into_iter().collect();
    let season_champs = current_season_champions_comps(ctx, sf_year);
    let champ_keeper = pick_champions_keeper(&season_champs);
    for &cid in &autumn {
        if all_champ.contains(&cid) && Some(cid) != champ_keeper {
            continue;
        }
        remap_cup_matches(ctx, cid, &tail);
    }

    // ---- ②③ YearSchedule 事件 ----
    remap_year_schedule(ctx, &summer_final, &tail);

    ctx.save_set_string(&key, "done");
    ctx.save_set_string(AUTUMN_FIX_VER_KEY, AUTUMN_FIX_LAYOUT_VER);
    ctx.save_set_string(
        "kpl_diag_autumn",
        &format!("tag={tag} 改期完成 v{} 小组={}~{} 淘汰={}~{}", AUTUMN_FIX_LAYOUT_VER, tail.group_start, tail.group_end, tail.ko_start, tail.ko_end),
    );
    let autumn_msg = format!(
        "年总与挑战者杯已整体后移：小组赛 {}~{}，淘汰赛 {}~{}（每日 3 场小组、1 场淘汰）。",
        tail.group_start, tail.group_end, tail.ko_start, tail.ko_end
    );
    for &tid in &all_real_kpl_team_ids(ctx) {
        ctx.news_push(tid, "赛季末杯赛改期", &autumn_msg, "KPL");
    }
}

/// 找到「与年总同届」的三个秋季杯赛容器 id（Champions / Challengers E / W）。
///
/// 判据：`Tournament.competitions` 里，该 `TournamentCompetition` 名下的
/// group/tournament 比赛**最早日期晚于夏季总决赛**。只返回能凑齐三家的情况
/// （Champions 必须有；两个挑战者杯必须都有），否则返回 None 让调用方跳过。
pub(crate) fn autumn_cup_comps(
    ctx: &StableServerCtx<'_>,
    summer_final: &str,
) -> Option<Vec<usize>> {
    let sf = summer_final.get(..10).unwrap_or("");
    let sf_year = sf.get(..4).unwrap_or("");
    let mut out: Vec<usize> = Vec::new();
    let mut has_champ = false;
    let mut east = false;
    let mut west = false;
    for tid in ctx.record_ids(RecordKindV1::Tournament) {
        let name = ctx
            .record_get_string(RecordKindV1::Tournament, tid, "name")
            .unwrap_or_default();
        let Some(cj) = ctx.record_get_json(RecordKindV1::Tournament, tid, "competitions") else {
            continue;
        };
        for cid in parse_ids(&cj) {
            // 这个容器名下的非 2099 比赛最早日期
            let mut earliest: Option<String> = None;
            for field in ["group_matches", "tournament_matches"] {
                let Some(mj) =
                    ctx.record_get_json(RecordKindV1::TournamentCompetition, cid, field)
                else {
                    continue;
                };
                for mid in parse_ids(&mj) {
                    let d = match_date(ctx, mid);
                    if d.len() >= 10 && !d.starts_with("2099") {
                        let day = d[..10].to_string();
                        if earliest.as_ref().map_or(true, |e| day < *e) {
                            earliest = Some(day);
                        }
                    }
                }
            }
            let Some(earliest) = earliest else { continue };
            if earliest.as_str() <= sf {
                continue; // 春季或更早的历史届
            }
            if !sf_year.is_empty() && !earliest.starts_with(sf_year) {
                continue; // 未来年份的容器绝不混入今年秋季改期
            }
            match name.as_str() {
                "Champions" => {
                    out.push(cid);
                    has_champ = true;
                }
                "Challengers E" => {
                    out.push(cid);
                    east = true;
                }
                "Challengers W" => {
                    out.push(cid);
                    west = true;
                }
                _ => {}
            }
        }
    }
    if has_champ && east && west {
        out.sort_unstable();
        out.dedup();
        Some(out)
    } else {
        None
    }
}

/// 同一届年总若被引擎建成多个容器，**只保留 id 最小那个**（最早建的原容器），
/// 其余容器的本届小组赛作废。纯函数，可单测。
///
/// ⚠️ 这条规则是**用户 2026-11-28 拍板**的，不是从机制推出来的 —— 必须记住。
///
/// 当时我以为「引擎只打一个容器，保留它最后建的那个（id 最大）」，
/// 于是先按 `max()` 写了。用户推档到 12-13 后实测发现**前提是错的**：
/// `Tournament 3.competitions = [3, 6]` 里两个 cid **各自独立开赛**，
/// 12-09~12-13 每天 6 场年总（cid3 三场 + cid6 三场），48 场小组赛全在打，
/// 还实测出 6 处「同一支队同一天打两场」（Team Liquid 12-09、paiN 12-10、
/// Team Heretics 12-11/12-12、T1 和 Team Liquid 12-13）。
///
/// 所以 keeper 的语义不是「挑引擎认的那个」（引擎全认），
/// 而是「**我们主动废掉哪一个**」。用户选保留 cid3（资格赛名单那一套）。
pub(crate) fn pick_champions_keeper(comps: &[usize]) -> Option<usize> {
    comps.iter().copied().min()
}

/// 淘汰赛的起点：接在小组赛**实际末日的次日**；没有小组赛时退回给定起点
/// （`tail.ko_start`）。纯函数，可单测 —— 这条规则踩过真坑（见 `remap_cup_matches`）。
pub(crate) fn ko_start_after(group_last: &Option<String>, ko_start: &str) -> String {
    group_last
        .as_ref()
        .map(|d| shift_day(d, 1))
        .unwrap_or_else(|| ko_start.to_string())
}

/// 把一个杯赛容器下的比赛按「块内第几天」整体平移到 SeasonTail 给的窗口。
/// 小组赛 → `group_start..`（每天最多 `TAIL_GROUP_PER_DAY` 场）；
/// 淘汰赛 → 接在**小组赛实际最后一天之后**（每天最多 `TAIL_KO_PER_DAY` 场）。
/// 平移保留每场的时刻；同一天内的相对时刻不变（引擎自己排好的顺序）。
///
/// ⚠️ **淘汰赛起点不能用 `tail.ko_start`**：`SeasonTail` 假设小组赛正好占
/// `TAIL_GROUP_DAYS` 个比赛日，但小组赛实际天数 = `场次 / 每天`. 实测 2026-11-28
/// 这份档：cid5 有 **28** 场小组赛（不止 24），按每天 3 场要 10 天，从 12-09 排到
/// 12-16 之外；而淘汰赛还按 `ko_start = 12-18` 之前的固定位置铺，两头就撞上了
/// —— 实测 `MAD Lions KOI` / `Team Vitality` 在 12-15 同时有小组赛和淘汰赛，
/// 违反用户硬要求「每队每天最多一场」。改成按小组赛实际末日顺推就彻底不会重叠。
pub(crate) fn remap_cup_matches(ctx: &mut StableServerCtx<'_>, cid: usize, tail: &SeasonTail) {
    // 0.8.0 瑞士轮模式（groups 不是 4 组×4 队）抽签时仅生成第 1 轮 8 场，第 2–5 轮由引擎动态生成；
    // 若把淘汰赛拉早到第 1 轮末日次日，会和第 2–5 轮撞车，因此瑞士轮下淘汰赛不早于 `tail.ko_start`。
    let is_swiss = ctx
        .record_get_json(RecordKindV1::TournamentCompetition, cid, "groups")
        .and_then(|g| parse_cup_groups(&g))
        .is_none();
    let mut group_last: Option<String> = None;
    let mut group_count = 0usize;
    for (field, start, per_day) in [
        ("group_matches", &tail.group_start, TAIL_GROUP_PER_DAY),
        ("tournament_matches", &tail.ko_start, TAIL_KO_PER_DAY),
    ] {
        let Some(mj) = ctx.record_get_json(RecordKindV1::TournamentCompetition, cid, field)
        else {
            continue;
        };
        let mids = parse_ids(&mj);
        if mids.is_empty() {
            continue;
        }
        let mut items: Vec<(String, usize)> = mids
            .iter()
            .map(|&m| (match_date(ctx, m), m))
            .filter(|(d, _)| !d.starts_with("2099"))
            .collect();
        if items.is_empty() {
            continue;
        }
        items.sort_by(|a, b| a.0.cmp(&b.0));
        let actual_start = if field == "tournament_matches" {
            let after_g = ko_start_after(&group_last, start);
            if is_swiss && group_count < 16 && after_g.as_str() < start.as_str() {
                start.clone()
            } else {
                after_g
            }
        } else {
            group_count = items.len();
            start.clone()
        };
        let days = spread_days(&actual_start, items.len(), per_day);
        if field == "group_matches" {
            group_last = days.last().cloned();
        }
        for (i, (orig, mid)) in items.iter().enumerate() {
            let time = orig
                .get(11..)
                .filter(|t| t.len() >= 8)
                .unwrap_or("19:00:00");
            let want = format!("{}T{time}", days[i]);
            if &want != orig {
                match_set_date(ctx, *mid, &want);
            }
        }
    }
}

/// 把 YearSchedule 里「夏季总决赛之后」的锦标赛事件整体平移到 SeasonTail 窗口。
///
/// 只动三类：
///   - `TournamentGroupMatch` / `TournamentMatch`：属于秋季日期块（> 夏季总决赛），
///     这些事件不带赛事 id，是**同届三杯共用**的，所以整体平移正好等于三杯一起。
///   - `DrawingTournamentGroup{ty:"Champions"}` → `draw_day`（分组抽签）。
///   - `DrawingTournament{ty:"Champions"}` → `ko_start` 前一天（淘汰赛抽签）。
pub(crate) fn remap_year_schedule(
    ctx: &mut StableServerCtx<'_>,
    summer_final: &str,
    tail: &SeasonTail,
) {
    let sf = summer_final.get(..10).unwrap_or("");
    for sid in ctx.record_ids(RecordKindV1::YearSchedule) {
        let Some(sched) = ctx.record_get_json(RecordKindV1::YearSchedule, sid, "schedules")
        else {
            continue;
        };
        let items = split_schedule_items(&sched);
        if items.is_empty() {
            continue;
        }
        let (out, changed) = retime_schedule(&items, sf, tail);
        if changed {
            let joined = format!("[{}]", out.join(","));
            rec_set_json(ctx, RecordKindV1::YearSchedule, sid, "schedules", &joined);
        }
    }
}

/// 纯函数：给定切好的日程条目、夏季总决赛日（`YYYY-MM-DD`）、目标窗口，
/// 返回（改期后的条目, 是否有变化）。**生产与测试共用**这一个函数，
/// 避免测试里再抄一份筛选逻辑 —— 「诊断工具抄被测逻辑」踩过的坑（2026-11-01）。
///
/// 规则：`TournamentGroupMatch` / `TournamentMatch` 里**日期晚于夏季总决赛**的
/// 那批（= 秋季三杯块，实测该块只有 Champions/东/西三个杯赛），按原日期稳定排序
/// 后第 i 条铺到 `group_start`/`ko_start`；两个 `ty:"Champions"` 的抽签事件
/// 分别落到 `draw_day` / `ko_start` 前一天。其余条目原样返回。
pub(crate) fn retime_schedule(
    items: &[String],
    sf: &str,
    tail: &SeasonTail,
) -> (Vec<String>, bool) {
    let sf_year = sf.get(..4).unwrap_or("");
    let in_autumn_window = |day: &str| -> bool {
        day > sf && (sf_year.is_empty() || day.starts_with(sf_year))
    };
    let mut g_idx: Vec<usize> = Vec::new();
    let mut k_idx: Vec<usize> = Vec::new();
    for (i, it) in items.iter().enumerate() {
        let Some(day) = schedule_item_day(it) else { continue };
        if !in_autumn_window(&day) {
            continue;
        }
        match schedule_item_kind(it).as_deref() {
            Some("TournamentGroupMatch") => g_idx.push(i),
            Some("TournamentMatch") => k_idx.push(i),
            _ => {}
        }
    }
    let day_key = |i: &usize| schedule_item_day(&items[*i]).unwrap_or_default();
    g_idx.sort_by_key(day_key);
    k_idx.sort_by_key(day_key);

    let mut changed = false;
    let mut out = items.to_vec();
    let g_days = spread_days(&tail.group_start, g_idx.len(), TAIL_GROUP_PER_DAY);
    for (n, &i) in g_idx.iter().enumerate() {
        let ni = schedule_item_with_day(&out[i], &g_days[n]);
        if ni != out[i] {
            out[i] = ni;
            changed = true;
        }
    }
    // 瑞士轮或加赛导致小组赛事件超出 `tail.ko_start` 时，淘汰赛与淘汰赛抽签必须顺推到小组赛末日之后，
    // 防止引擎在瑞士轮未打完时触发 `DrawingTournament` 报错。
    let actual_ko_start = match g_days.last() {
        Some(gl) => {
            let next = shift_day(gl, 1);
            if next.as_str() > tail.ko_start.as_str() {
                next
            } else {
                tail.ko_start.clone()
            }
        }
        None => tail.ko_start.clone(),
    };
    let k_days = spread_days(&actual_ko_start, k_idx.len(), TAIL_KO_PER_DAY);
    for (n, &i) in k_idx.iter().enumerate() {
        let ni = schedule_item_with_day(&out[i], &k_days[n]);
        if ni != out[i] {
            out[i] = ni;
            changed = true;
        }
    }
    // 两个带 ty 的 Champions 抽签事件：限定同年且晚于夏季总决赛，绝不误动历史届或未来年份。
    for i in 0..out.len() {
        if schedule_item_day(&out[i]).map_or(true, |d| !in_autumn_window(&d)) {
            continue;
        }
        let kind = schedule_item_kind(&out[i]).unwrap_or_default();
        let is_champ = out[i].contains("\"Champions\"");
        let target = if kind == "DrawingTournamentGroup" && is_champ {
            Some(tail.draw_day.clone())
        } else if kind == "DrawingTournament" && is_champ {
            Some(shift_day(&actual_ko_start, -1))
        } else {
            None
        };
        if let Some(day) = target {
            let ni = schedule_item_with_day(&out[i], &day);
            if ni != out[i] {
                out[i] = ni;
                changed = true;
            }
        }
    }
    (out, changed)
}

/// 某队属于资格赛的哪一组，只给诊断输出用（`M` 大师 / `E` 精英 / `?` 不在名单）。
pub(crate) fn qual_group_of(st: &QualState, team: usize) -> char {
    if st.masters.contains(&team) {
        'M'
    } else if st.elite.contains(&team) {
        'E'
    } else {
        '?'
    }
}

/// 把同分块的 BO1 结果并进战绩：块内每队与块内其它队各打一场，赢的 +1。
/// BO1 只用于**块内定序**，不加总胜场（否则会把 1 胜队抬到 2 胜队前面）。
pub(crate) fn apply_tiebreaks(
    mrec: &mut [QualRec],
    erec: &mut [QualRec],
    mblocks: &[Vec<usize>],
    eblocks: &[Vec<usize>],
    tb_pairs: &[(usize, usize)],
    tb_results: &[Option<(usize, i64, i64)>],
) {
    // BO1 得分表：team → 块内小积分。
    let mut bonus: HashMap<usize, i64> = HashMap::new();
    for (i, &(a, b)) in tb_pairs.iter().enumerate() {
        let Some(Some((winner, _, _))) = tb_results.get(i) else {
            continue;
        };
        *bonus.entry(*winner).or_insert(0) += 1;
        // 确保双方都有一条（输了也要占位，值 0）
        bonus.entry(a).or_insert(0);
        bonus.entry(b).or_insert(0);
    }
    // 只在「同分块」内部按 BO1 小积分重排，跨块的胜负关系不动。
    //
    // ⚠️ 必须**整条记录**一起重排，不能只换 `team` 字段：`wins` / `set_diff`
    // 是跟着队伍走的，只挪队名会把甲的战绩留在乙的位置上 —— 看上去排对了，
    // 实际每队拿到的是别人的净胜小分。（第一版就是这么错的，被
    // `tiebreak_reorders_within_block_only` 抓住。）
    let reorder = |recs: &mut [QualRec], blocks: &[Vec<usize>]| {
        for blk in blocks {
            // 这些位置属于本块（按位置升序，写回时按顺序铺）。
            let mut positions: Vec<usize> = blk
                .iter()
                .filter_map(|t| recs.iter().position(|r| r.team == *t))
                .collect();
            positions.sort_unstable();
            if positions.len() < 2 {
                continue;
            }
            let mut block: Vec<QualRec> = positions.iter().map(|&p| recs[p]).collect();
            block.sort_by(|a, b| {
                bonus
                    .get(&b.team)
                    .copied()
                    .unwrap_or(0)
                    .cmp(&bonus.get(&a.team).copied().unwrap_or(0))
                    // BO1 也同分时保留原来的小分序（降序，和 qual_sort 一致）
                    .then(b.set_diff.cmp(&a.set_diff))
                    .then(a.team.cmp(&b.team))
            });
            for (&p, r) in positions.iter().zip(block.iter()) {
                recs[p] = *r;
            }
        }
    };
    reorder(mrec, mblocks);
    reorder(erec, eblocks);
}

/// 把队名补齐到 `cols` 个「显示列」宽，用于两栏并排。
///
/// 新闻正文是比例字体，中文（全角）与英文（半角）宽度不同，纯空格补不齐。
/// 按「中文算 2 列、其余算 1 列」估算显示宽度，再补空格 —— 虽不能做到像素级
/// 对齐，但两栏的起始位置能基本对齐，比每队占一行省一半行数。
pub(crate) fn pad_display(s: &str, cols: usize) -> String {
    let w: usize = s
        .chars()
        .map(|c| if (c as u32) >= 0x2E80 { 2 } else { 1 })
        .sum();
    let mut out = String::from(s);
    for _ in w..cols {
        out.push(' ');
    }
    out
}

pub(crate) fn push_qual_scheduled_news(ctx: &mut StableServerCtx<'_>, split: &QualSplit, start: &str) {
    //
    // 排版（用户 2026-11-25 定）：大师组与精英组**左右并排**，直进队单独一段。
    // 原先是每队一行共 28 行，超出新闻正文可视高度（`content_news.ui` 里
    // `#list:scroll_view` 高 830px），用户看到的是「竖着超出最下方」。
    // 并排后降到约 10 行，一屏放得下。
    const COL: usize = 30; // 左栏宽度（显示列）
    let mut lines = String::from("年总资格赛（擂台赛）已排定\n");
    lines.push_str(&format!(
        "{} 场跨组单循环 BO5，每天 {} 场，起始 {}。\n\n",
        MASTERS_SIZE * ELITE_SIZE,
        QUAL_MATCHES_PER_DAY,
        start
    ));
    lines.push_str(&format!(
        "{}| 精英组\n",
        pad_display("大师组", COL)
    ));
    let n = split.masters.len().max(split.elite.len());
    for i in 0..n {
        let left = split
            .masters
            .get(i)
            .map(|&t| pad_display(&format!("M{} {}", i + 1, team_name(ctx, t)), COL))
            .unwrap_or_else(|| " ".repeat(COL));
        let right = split
            .elite
            .get(i)
            .map(|&t| format!("E{} {}", i + 1, team_name(ctx, t)))
            .unwrap_or_default();
        lines.push_str(&format!("{}| {}\n", left, right));
    }
    // 直进名单：一行两队，省行数。
    lines.push_str("\n直进年总（积分 1-8 名）：\n");
    for chunk in split.direct.chunks(2) {
        let a = team_name(ctx, chunk[0]);
        let line = match chunk.get(1) {
            Some(&b) => format!("  {}| {}", pad_display(&a, COL), team_name(ctx, b)),
            None => format!("  {}", a),
        };
        lines.push_str(&format!("{}\n", line));
    }
    let body = lines.clone();
    for tid in all_real_kpl_team_ids(ctx) {
        ctx.news_push(tid, "年总资格赛对阵", &body, "KPL");
    }
}

pub(crate) fn push_qual_final_news(
    ctx: &mut StableServerCtx<'_>,
    split: &QualSplit,
    out: &QualOutcome,
    final16: &[usize],
) {
    // 排版同 `push_qual_scheduled_news`：两栏并排、每段尽量压行，
    // 免得超出新闻正文 830px 的可视高度。
    const COL: usize = 26;
    let mut lines = String::from("年总 16 强产生\n\n");
    lines.push_str("积分 1-8 直进：\n");
    for chunk in split.direct.chunks(2) {
        let a = team_name(ctx, chunk[0]);
        let line = match chunk.get(1) {
            Some(&b) => format!("  {}| {}", pad_display(&a, COL), team_name(ctx, b)),
            None => format!("  {}", a),
        };
        lines.push_str(&format!("{}\n", line));
    }
    lines.push_str("\n大师组前 4：\n");
    for chunk in out.masters_direct.chunks(2) {
        let a = team_name(ctx, chunk[0]);
        let line = match chunk.get(1) {
            Some(&b) => format!("  {}| {}", pad_display(&a, COL), team_name(ctx, b)),
            None => format!("  {}", a),
        };
        lines.push_str(&format!("{}\n", line));
    }
    lines.push_str(&format!("\n精英组第 1：{}\n", team_name(ctx, out.elite_direct)));
    lines.push_str("\n突围赛晋级：\n");
    let rest: Vec<&usize> = final16.iter().skip(split.direct.len() + MASTERS_DIRECT + 1).collect();
    for chunk in rest.chunks(2) {
        let a = team_name(ctx, *chunk[0]);
        let line = match chunk.get(1) {
            Some(&&b) => format!("  {}| {}", pad_display(&a, COL), team_name(ctx, b)),
            None => format!("  {}", a),
        };
        lines.push_str(&format!("{}\n", line));
    }
    lines.push_str(&format!("\n淘汰：精英组第 6 {}\n", team_name(ctx, out.eliminated)));
    let body = lines.clone();
    for tid in all_real_kpl_team_ids(ctx) {
        ctx.news_push(tid, "年总 16 强", &body, "KPL");
    }
}

/// 赛季末各阶段的**起始日**（都由夏季总决赛日期正推）。
///
/// 天数常量见 `TAIL_*`。这里只算日期，不碰任何记录 —— 纯函数，可单测。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SeasonTail {
    /// 擂台赛首日。
    pub(crate) qual_start: String,
    /// 擂台赛最后一天（36 场 / 每天 3 场）。
    pub(crate) qual_end: String,
    /// BO1 最坏情况的首日（紧接擂台赛）。
    pub(crate) bo1_start: String,
    /// BO1 最坏情况的最后一天。
    pub(crate) bo1_end: String,
    /// 突围赛日。
    pub(crate) breaker_day: String,
    /// 抽签日（三容器同步）。
    pub(crate) draw_day: String,
    /// 小组赛首日。
    pub(crate) group_start: String,
    /// 小组赛最后一天。
    pub(crate) group_end: String,
    /// 淘汰赛首日。
    pub(crate) ko_start: String,
    /// 淘汰赛最后一天（最差年份应正好落在 12-31）。
    pub(crate) ko_end: String,
}

impl SeasonTail {
    /// 由「夏季总决赛日期」正推整套赛程。
    pub(crate) fn from_summer_final(summer_final: &str) -> Option<Self> {
        let base = summer_final.get(..10)?;
        // 游标：当前可用的第一天。`take(n)` 占用 n 天并返回 (首日, 末日)。
        let mut cur = shift_day(base, TAIL_GAP_AFTER_SUMMER + 1);
        let take = |cur: &mut String, days: i64| -> (String, String) {
            let a = cur.clone();
            let b = shift_day(&a, days - 1);
            *cur = shift_day(&b, 1);
            (a, b)
        };
        let skip = |cur: &mut String, days: i64| {
            if days > 0 {
                *cur = shift_day(cur, days);
            }
        };
        let (qual_start, qual_end) = take(&mut cur, TAIL_QUAL_DAYS);
        let (bo1_start, bo1_end) = take(&mut cur, TAIL_BO1_DAYS);
        skip(&mut cur, TAIL_GAP_AFTER_BO1);
        let (breaker_day, _) = take(&mut cur, TAIL_BREAKER_DAYS);
        skip(&mut cur, TAIL_GAP_AFTER_BREAKER);
        let (draw_day, _) = take(&mut cur, 1);
        skip(&mut cur, TAIL_GAP_AFTER_DRAW);
        let (group_start, group_end) = take(&mut cur, TAIL_GROUP_DAYS);
        skip(&mut cur, TAIL_LINK_DAYS);
        let (ko_start, ko_end) = take(&mut cur, TAIL_KO_DAYS);
        Some(Self {
            qual_start,
            qual_end,
            bo1_start,
            bo1_end,
            breaker_day,
            draw_day,
            group_start,
            group_end,
            ko_start,
            ko_end,
        })
    }
}

// ======================== 秋季三杯（年总 + 同期两个挑战者杯）改期 ========================
//
// **要解决的问题**：引擎把「年总 Champions」和「挑战者杯东/西」的 24 场小组赛 +
// 14 场淘汰赛排在 11-01~12-20，正好压在资格赛（擂台赛 11-01~11-12）上 ——
// 实测同一支队（T1/Gen.G/KT/G2/FURIA/Fluxo）会被两边同时排到，一天两场。
// mod 的赛季末排期（`SeasonTail`）本来就把这三个杯赛算进了 12-09~12-31，
// 但引擎自己排的日子不会跟着走，于是必须由 mod 把它们**整体平移到**目标日。
//
// **为什么能"精确只改这三个"**：YearSchedule 事件体只有 `{index,round}`，不带
// 赛事 id，单个事件是"同届全部杯赛共用"的；但实测秋季（10-26 之后）的
// YearSchedule 事件**恰好只有** Champions / ChallengersEastern / ChallengersWestern
// 这三个（Tournament.competitions 映射：Champions=[3]、东=[1,4]、西=[2,5]），
// 三者又**共用同一套日期网格**（小组 24 = 每天 3 场 × 8 天、淘汰 14 = 每天 1 场）。
// 所以把"夏季总决赛之后"这个日期块**整体**平移到目标日，动的正好就是这三家，
// 一个不多一个不少 —— 这满足"精确只改年总和与年总同时的挑战者杯"。
//
// **为什么"每队每天最多一场"是白送的**：引擎已排好的秋季三杯逐日拆队核对，
// 实测每天 3 场、6 支不同队、无重复（小组 8 天全如此；淘汰赛每天 1 场也不可能
// 撞队）。所以**不重排配对，只把每条事件/比赛按"块内第几天"整体平移**，就天然
// 保持一队一天一场。目标排期只要满足「每天最多 3 场小组、每天最多 1 场淘汰」。
//
// **跳过判据（2026-11-28 用户改定）**：只靠「本赛季秋季杯赛一场都没打」，
// 不再用「首次读到存档就跳过一季」的基线标记 —— 那个会让**每一份新档**都白跳一季。
//
// 安全性来自 `any_played`：只要三个容器里有任何一场小组/淘汰赛已打完、或整届
// finalized，就整季不动并记 skip（改期 = 篡改战绩）。新档从赛季初就能生效。
// 「已排赛程被改」是接受的代价：赛季初容器才建出来、还没开打，改日期不产生假战绩。
pub(crate) const FIX_AUTUMN_CUPS: bool = true;

/// 年总改期开关的存档键前缀（后缀 = 本季 tag，与资格赛同一套赛季标识）。
pub(crate) const AUTUMN_FIX_PREFIX: &str = "autumn_fix_";

/// 改期**布局算法**的版本号。算法一改就 +1，老存档读到时会**重排一次**未打的场次。
///
/// 为什么必须有：`autumn_fix_{tag}` 这个幂等键一旦写成 `done`，后续版本就再也
/// 不会重跑 —— 于是修好布局算法也落不到已有存档上（实测 1.6.39 就是这样：
/// 淘汰赛仍停在 12-15、和小组赛撞日）。版本号让「升级后重排一次」成为可能，
/// 而安全性仍由 `any_played` 保证（已开打的绝不重排）。
///
/// v1 = 淘汰赛按固定 `ko_start` 铺（会与小组赛撞日）
/// v2 = 淘汰赛接在小组赛实际末日之后
pub(crate) const AUTUMN_FIX_LAYOUT_VER: &str = "2";

/// 记录「本存档已按哪个布局版本排过」的键。
pub(crate) const AUTUMN_FIX_VER_KEY: &str = "autumn_fix_ver";

/// `maybe_fix_autumn_cups` 的幂等决策（纯逻辑，可单测）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum AutumnGate {
    /// 本季已记录过 done/skip ⇒ 什么都不做。
    AlreadyHandled,
    /// 可以真正改期。
    Proceed,
}

/// 闸门逻辑：只看本季后缀键。不含时间/比赛状态 —— 那由调用方用
/// `any_played` 单独判（比赛状态要读记录，没法纯函数测）。
pub(crate) fn autumn_gate(existing_key: Option<&str>) -> AutumnGate {
    match existing_key {
        Some("done") | Some("skip") => AutumnGate::AlreadyHandled,
        _ => AutumnGate::Proceed,
    }
}

/// 这次到底要不要跑改期：**布局版本变了就必须重跑一次**，否则才认本季的
/// done/skip 键。安全性不在这里 —— 已开打的场次由调用方的 `any_played` 拦住，
/// 所以「版本升级后重排」永远只会动没打过的比赛。
pub(crate) fn autumn_should_run(
    existing_key: Option<&str>,
    saved_ver: Option<&str>,
    cur_ver: &str,
) -> bool {
    if saved_ver != Some(cur_ver) {
        return true; // 布局算法升级：忽略旧的 done/skip，重排一次
    }
    autumn_gate(existing_key) == AutumnGate::Proceed
}

/// 把整份 `schedules` JSON 数组切成条目（顶层 `["日期",{...}]` 各一条），保留原文。
pub(crate) fn split_schedule_items(sched: &str) -> Vec<String> {
    // 数组内容形如 `["2026-11-07",{"TournamentGroupMatch":{...}}],["..."]`
    let s = sched.trim();
    let s = s.strip_prefix('[').unwrap_or(s);
    let s = s.strip_suffix(']').unwrap_or(s);
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start: Option<usize> = None;
    let mut in_str = false;
    let mut esc = false;
    for (i, &c) in b.iter().enumerate() {
        if in_str {
            if esc {
                esc = false;
            } else if c == b'\\' {
                esc = true;
            } else if c == b'"' {
                in_str = false;
            }
            continue;
        }
        match c {
            b'"' => in_str = true,
            b'[' | b'{' => {
                if depth == 0 && start.is_none() {
                    start = Some(i);
                }
                depth += 1;
            }
            b']' | b'}' => {
                depth -= 1;
                if depth == 0 {
                    if let Some(st) = start.take() {
                        out.push(s[st..=i].to_string());
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// 一条日程条目的日期（`["2026-11-07",{...}]` → `"2026-11-07"`）。
pub(crate) fn schedule_item_day(item: &str) -> Option<String> {
    let i = item.find('"')?;
    let rest = &item[i + 1..];
    let j = rest.find('"')?;
    Some(rest[..j].to_string())
}

/// 一条日程条目的赛事名（`{"TournamentGroupMatch":{...}}` → `"TournamentGroupMatch"`）。
pub(crate) fn schedule_item_kind(item: &str) -> Option<String> {
    let b = item.find('{')?;
    let rest = &item[b + 1..];
    let i = rest.find('"')?;
    let rest2 = &rest[i + 1..];
    let j = rest2.find('"')?;
    Some(rest2[..j].to_string())
}

/// 改掉一条日程条目的日期，保留后面的正文不动。
pub(crate) fn schedule_item_with_day(item: &str, day: &str) -> String {
    // 只替换第一个字符串字面量（日期）。正文里也引号，所以手工定位。
    let i = match item.find('"') {
        Some(v) => v,
        None => return item.to_string(),
    };
    let rest = &item[i + 1..];
    let j = match rest.find('"') {
        Some(v) => v,
        None => return item.to_string(),
    };
    let mut out = String::with_capacity(item.len() + 4);
    out.push_str(&item[..=i]);
    out.push_str(day);
    out.push_str(&rest[j..]);
    out
}

/// 把按原日期排好序的 N 条序列，铺到从 `start` 起的连续日：每天最多 `per_day` 条。
/// 返回每条应落在的日期（`YYYY-MM-DD`），与输入顺序一一对应。
///
/// 纯函数，可单测。保证「同一天不超过 per_day 条」——配合引擎原本
/// 「每队每天最多一场」的排法，改期后仍然一队一天最多一场。
pub(crate) fn spread_days(start: &str, n: usize, per_day: usize) -> Vec<String> {
    if per_day == 0 || n == 0 {
        return Vec::new();
    }
    (0..n)
        .map(|i| shift_day(start, (i / per_day) as i64))
        .collect()
}


// ============================ 突围赛：挑对手通道 ============================

/// 存档键：突围赛面板数据（客户端读，服务端写）。
pub(crate) const BREAKER_BOARD_KEY: &str = "kpl_breaker_board";

/// 突围赛的权威状态，从存档键读出来后**一次性**交给纯函数判定。
///
/// 抽成 struct 是为了让「能不能接受这次挑选」可以用行为测试（不需要活的
/// `StableServerCtx`）。2026-11-27 实测过：只做源码字符串扫描的测试，
/// 把 `else if sender == seed6` 改成 `else if false`、或删掉「挑过不许改」
/// 的门，它照样全绿 —— 那是假绿，不是测试。
#[derive(Clone, Debug)]
pub(crate) struct BreakerState {
    /// 本届是否已布置（`brk_setup`）。
    pub(crate) setup: bool,
    /// 是否已定稿（`brk_done`）。
    pub(crate) done: bool,
    /// 已有对阵（`brk_pairs` 解析结果）。
    pub(crate) pairs: Vec<(usize, usize)>,
    /// 已有的挑选（`brk_pick0/1`）。**含 AI 代选**，用于重算 pairs。
    pub(crate) picks: Vec<Option<usize>>,
    /// 哪几次是**玩家亲手挑的**（`brk_own0/1`）。只有这些不可改；
    /// 代选出来的还允许玩家覆盖（见 `decide_breaker_pick` 注释）。
    pub(crate) own: Vec<bool>,
    /// 哪些场次已经开打（按 `pairs` 下标）。
    pub(crate) played: Vec<bool>,
}

/// 判定一次挑选请求的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PickDecision {
    /// 接受：落到第 `slot` 次选择，且这是**新的完整对阵**。
    ///
    /// `picks` 是**重代选后**的完整选择表（含其它道位），必须原样落盘：
    /// 玩家替 S5 换了对手后，S6 原先的代选可能正好被拿走，要重新分配，
    /// 否则 `breaker_pairs` 只会算出一条对阵、把另外两场抹掉。
    Accept {
        slot: usize,
        pairs: [Option<(usize, usize)>; BREAKER_MATCHES],
        picks: Vec<Option<usize>>,
    },
    Reject(&'static str),
}

/// 纯函数：判定 `sender` 挑 `want` 是否合法。
///
/// 校验链（每一条都有对应的失败测试，少一条就能被伪造命令绕过）：
///   ① 本届已布置、且还没定稿；
///   ② `sender` 必须是大师 5 或大师 6（其他队没有挑选权）；
///   ③ 那支大师**自己还没亲手挑过**（挑过就不许改 —— 比赛可能已开打）。
///      ⚠️ 布置时 AI 代选写进 `pairs` 但**不写 `picks`**，所以
///      `picks[slot]` 为空 + `pairs` 里已有对阵 = 「代选排的，玩家还能改」。
///      这正是布置当天玩家打开面板要改的场景，必须允许。
///   ④ `want` 必须在可挑的精英队里、且没被另一支大师挑走；
///   ⑤ 要改动的场次必须**还没开打**（历史战绩不可篡改）。
pub(crate) fn decide_breaker_pick(
    st: &BreakerState,
    seed5: usize,
    seed6: usize,
    pickable: &[usize],
    sender: usize,
    want: usize,
) -> PickDecision {
    if !st.setup {
        return PickDecision::Reject("尚未布置突围赛");
    }
    if st.done {
        return PickDecision::Reject("突围赛已定稿");
    }
    let slot = if sender == seed5 {
        0usize
    } else if sender == seed6 {
        1usize
    } else {
        return PickDecision::Reject("只有大师 5 / 大师 6 有挑选权");
    };
    // 只挡「玩家亲手挑过」。代选出来的允许覆盖（布置当天玩家来改是常态）。
    if st.own.get(slot).copied().unwrap_or(false) {
        return PickDecision::Reject("这支队已经挑过了");
    }
    // 另一支大师**亲手挑过**的对手不能被抢（代选的可以，会被重代选挤走）。
    if let Some(other) = st.picks.get(1 - slot).copied().flatten() {
        if st.own.get(1 - slot).copied().unwrap_or(false) && other == want {
            return PickDecision::Reject("已被另一支大师挑走");
        }
    }
    let mut trial: Vec<Option<usize>> =
        (0..BREAKER_CHOICES).map(|i| st.picks.get(i).copied().flatten()).collect();
    trial[slot] = Some(want);
    // 被弹掉的道位（另一支大师）不保留旧代选 —— 它挑的正是 want 才需要换，
    // 其余情况保不保留都无妨，但清空更贴近「重新分配」的语义。
    trial[1 - slot] = if st.own.get(1 - slot).copied().unwrap_or(false) {
        trial[1 - slot]
    } else {
        None
    };
    let picks = breaker_auto_picks(pickable, &trial);
    let want_pairs = breaker_pairs(seed5, seed6, pickable, &picks);
    if want_pairs[slot].is_none() {
        return PickDecision::Reject("不是可挑的对手（不在候选 / 已被挑走）");
    }
    // 要改动的场次不能已经开打。
    for i in 0..BREAKER_MATCHES {
        let Some((a, b)) = want_pairs[i] else { continue };
        if st.pairs.get(i) == Some(&(a, b)) {
            continue;
        }
        if st.played.get(i).copied().unwrap_or(false) {
            return PickDecision::Reject("该场次已开打，不能改对阵");
        }
    }
    PickDecision::Accept {
        slot,
        pairs: want_pairs,
        picks,
    }
}

/// 读存档 → 调 `decide_breaker_pick` → 落地。返回落到第几次选择。
///
/// `Err` 是**可以告诉玩家的拒绝理由**；`None` 分支（本届没布置等）也走 `Err`，
/// 因为客户端只会把它显示出来，不需要区分。
pub(crate) fn accept_breaker_pick(
    ctx: &mut StableServerCtx<'_>,
    sender: usize,
    want: usize,
) -> Result<usize, &'static str> {
    let Some(tag) = current_qual_tag(ctx) else {
        return Err("本届资格赛还没排出来");
    };
    let Some((seed5, seed6)) = breaker_seeds(ctx, tag) else {
        return Err("尚未布置突围赛");
    };
    let Some(pickable) = breaker_pickable(ctx, tag) else {
        return Err("尚未布置突围赛");
    };
    let Some(mids) = save_id_list(ctx, &format!("{BREAKER_SLOT_PREFIX}mids_{}", tag)) else {
        return Err("尚未布置突围赛");
    };
    let Some(pairs_raw) = ctx.save_get_string(&format!("{BREAKER_SLOT_PREFIX}pairs_{}", tag))
    else {
        return Err("尚未布置突围赛");
    };
    let st = BreakerState {
        setup: ctx
            .save_get_string(&format!("{BREAKER_SLOT_PREFIX}setup_{}", tag))
            .is_some(),
        done: ctx
            .save_get_string(&format!("{BREAKER_SLOT_PREFIX}done_{}", tag))
            .is_some(),
        pairs: pairs_raw
            .split(';')
            .filter_map(|p| {
                let mut it = p.split(',');
                Some((it.next()?.trim().parse().ok()?, it.next()?.trim().parse().ok()?))
            })
            .collect(),
        picks: (0..BREAKER_CHOICES)
            .map(|i| {
                ctx.save_get_string(&format!("{BREAKER_SLOT_PREFIX}pick{i}_{}", tag))
                    .and_then(|s| s.trim().parse::<usize>().ok())
            })
            .collect(),
        own: (0..BREAKER_CHOICES)
            .map(|i| {
                ctx.save_get_string(&format!("{BREAKER_SLOT_PREFIX}own{i}_{}", tag))
                    .is_some()
            })
            .collect(),
        played: mids.iter().map(|&m| is_played(ctx, m)).collect(),
    };
    let (slot, pairs, new_picks) =
        match decide_breaker_pick(&st, seed5, seed6, &pickable, sender, want) {
            PickDecision::Accept { slot, pairs, picks } => (slot, pairs, picks),
            PickDecision::Reject(why) => return Err(why),
        };
    // 落地：只改还没打的场次。
    for i in 0..BREAKER_MATCHES {
        let Some((a, b)) = pairs[i] else { continue };
        if st.pairs.get(i) == Some(&(a, b)) {
            continue;
        }
        let Some(&mid) = mids.get(i) else {
            return Err("对阵记录缺失");
        };
        if !set_match_teams(ctx, mid, a, b) {
            return Err("写比赛记录失败");
        }
    }
    ctx.save_set_string(
        &format!("{BREAKER_SLOT_PREFIX}pairs_{}", tag),
        &pairs
            .iter()
            .flatten()
            .map(|(a, b)| format!("{},{}", a, b))
            .collect::<Vec<_>>()
            .join(";"),
    );
    // 落盘**完整**的选择表（含被重代选挪动的另一道位），不只是本次的 want。
    for (i, p) in new_picks.iter().enumerate() {
        if let Some(t) = p {
            ctx.save_set_string(
                &format!("{BREAKER_SLOT_PREFIX}pick{i}_{}", tag),
                &t.to_string(),
            );
        }
    }
    // 只有玩家命令走这里 ⇒ 这个道位从此不可改。
    ctx.save_set_string(&format!("{BREAKER_SLOT_PREFIX}own{}_{}", slot, tag), "1");
    Ok(slot)
}

/// 本届资格赛 tag（按当前年份隔离：同年沿用已布置 tag，跨年切换新 tag）。
pub(crate) fn current_qual_tag(ctx: &StableServerCtx<'_>) -> Option<usize> {
    let tags = existing_qual_tags(ctx);
    if let Some(cur_year) = current_season_year(ctx) {
        if let Some(t) = tags
            .iter()
            .copied()
            .find(|&t| qual_tag_year(ctx, t).as_deref() == Some(cur_year.as_str()))
        {
            return Some(t);
        }
        // 当年尚未布置资格赛：用当前 S 容器首场 id 作为新一年 tag（绝不复用去年的旧 tag）。
        return sab_comps(ctx)
            .or_else(|| sab_comps_all(ctx))
            .and_then(|c| comp_mids(ctx, c.s))
            .and_then(|v| v.first().copied());
    }
    tags.last().copied().or_else(|| {
        sab_comps(ctx)
            .or_else(|| sab_comps_all(ctx))
            .and_then(|c| comp_mids(ctx, c.s))
            .and_then(|v| v.first().copied())
    })
}

/// 突围赛两个有挑选权的大师（大师 5、大师 6）。
///
/// 读的是**布置时落盘的对阵**，不从年总榜重算 —— 榜会变（资格赛有加赛），
/// 而配对一旦排下去就必须稳定，否则「谁有挑选权」会中途换人。
pub(crate) fn breaker_seeds(ctx: &StableServerCtx<'_>, tag: usize) -> Option<(usize, usize)> {
    let pairs_raw = ctx.save_get_string(&format!("{BREAKER_SLOT_PREFIX}pairs_{}", tag))?;
    let mut it = pairs_raw.split(';');
    let a = it.next()?.split(',').next()?.trim().parse().ok()?;
    let b = it.next()?.split(',').next()?.trim().parse().ok()?;
    Some((a, b))
}

/// 可挑的精英队 = 突围赛里的精英部分。
pub(crate) fn breaker_pickable(ctx: &StableServerCtx<'_>, tag: usize) -> Option<Vec<usize>> {
    let pairs_raw = ctx.save_get_string(&format!("{BREAKER_SLOT_PREFIX}pairs_{}", tag))?;
    let mut out = Vec::new();
    for p in pairs_raw.split(';') {
        let mut it = p.split(',');
        out.push(it.next()?.trim().parse::<usize>().ok()?);
        out.push(it.next()?.trim().parse::<usize>().ok()?);
    }
    // 精英队 = 所有对阵里「不是那两支大师」的队。
    let (s5, s6) = breaker_seeds(ctx, tag)?;
    out.retain(|&t| t != s5 && t != s6);
    out.sort_unstable();
    out.dedup();
    Some(out)
}

/// 收到命令后的处理：从 `ctx` 里找待处理的挑选。
///
/// 真正的命令在 `handle_command` 里已当场落地（那里能拿到 `sender_team_id`）。
/// 这个函数是**兜底**：把「已落地的挑选」按最新对阵重排一次，保证
/// `brk_pairs_` 与 `brk_mids_` 一致（引擎重建 Match 时 team 字段可能被回滚）。
pub(crate) fn apply_breaker_picks(ctx: &mut StableServerCtx<'_>) {
    let Some(tag) = current_qual_tag(ctx) else {
        return;
    };
    if ctx
        .save_get_string(&format!("{BREAKER_SLOT_PREFIX}setup_{}", tag))
        .is_none()
    {
        return;
    }
    let Some(pairs_raw) = ctx.save_get_string(&format!("{BREAKER_SLOT_PREFIX}pairs_{}", tag)) else {
        return;
    };
    let Some(mids) = save_id_list(ctx, &format!("{BREAKER_SLOT_PREFIX}mids_{}", tag)) else {
        return;
    };
    let pairs: Vec<(usize, usize)> = pairs_raw
        .split(';')
        .filter_map(|p| {
            let mut it = p.split(',');
            Some((it.next()?.trim().parse().ok()?, it.next()?.trim().parse().ok()?))
        })
        .collect();
    for (i, &(a, b)) in pairs.iter().enumerate() {
        let Some(&mid) = mids.get(i) else { continue };
        if is_played(ctx, mid) {
            continue;
        }
        let ca = match_side(ctx, mid, "team1")
            .and_then(|j| j.find("\"Normal\"").and_then(|p| parse_ids(&j[p..]).first().copied()));
        let cb = match_side(ctx, mid, "team2")
            .and_then(|j| j.find("\"Normal\"").and_then(|p| parse_ids(&j[p..]).first().copied()));
        if ca != Some(a) || cb != Some(b) {
            let _ = set_match_teams(ctx, mid, a, b);
        }
    }
}

/// 把突围赛面板数据落盘（客户端只读）。
///
/// 格式（制表符分隔，首行版本 + 状态）：
///   v1\t<状态>  状态：none / ready / done
///   P\t<第几场>\t<队A>\t<队B>\t<日期>\t<结果>\n  —— 3 行对阵
///   S\t<seed5>\t<seed6>\n                 —— 有挑选权的两队
///   C\t<可挑的队 id 逗号列表>\n
///   K\t<玩家亲手挑 0>\t<玩家亲手挑 1>\n    —— 空 = 玩家还能挑/该道位是代选
///   A\t<实际对手 0>\t<实际对手 1>\n        —— 含 AI 代选；客户端用它算「哪些已被占」
///
/// `K` 与 `A` 分开是必需的：面板要同时回答两个问题 ——
///   「我还能不能挑」（看 K：空 = 能挑）和「候选里哪些已经被占」（看 A）。
/// 只看 K 会把另一支大师的**代选**当成空闲，玩家点下去就被服务端拒。
pub(crate) fn publish_breaker_board(ctx: &mut StableServerCtx<'_>) {
    let mut out = String::from("v1\tnone\n");
    if let Some(tag) = current_qual_tag(ctx) {
        let setup = ctx
            .save_get_string(&format!("{BREAKER_SLOT_PREFIX}setup_{}", tag))
            .is_some();
        if setup {
            let done = ctx
                .save_get_string(&format!("{BREAKER_SLOT_PREFIX}done_{}", tag))
                .is_some();
            out = format!("v1\t{}\n", if done { "done" } else { "ready" });
            if let (Some((s5, s6)), Some(pickable)) =
                (breaker_seeds(ctx, tag), breaker_pickable(ctx, tag))
            {
                out.push_str(&format!("S\t{s5}\t{s6}\n"));
                out.push_str(&format!(
                    "C\t{}\n",
                    pickable
                        .iter()
                        .map(|x| x.to_string())
                        .collect::<Vec<_>>()
                        .join(",")
                ));
            }
            if let Some(pairs) = ctx.save_get_string(&format!("{BREAKER_SLOT_PREFIX}pairs_{}", tag)) {
                let mids = save_id_list(ctx, &format!("{BREAKER_SLOT_PREFIX}mids_{}", tag))
                    .unwrap_or_default();
                for (i, p) in pairs.split(';').enumerate() {
                    let mut it = p.split(',');
                    let (Some(a), Some(b)) = (it.next(), it.next()) else { continue };
                    let date = mids
                        .get(i)
                        .map(|&m| match_date(ctx, m))
                        .unwrap_or_default();
                    let res = mids
                        .get(i)
                        .and_then(|&m| match_result(ctx, m))
                        .map(|(w, s1, s2)| format!("{w}:{s1}:{s2}"))
                        .unwrap_or_default();
                    out.push_str(&format!(
                        "P\t{}\t{}\t{}\t{}\t{}\n",
                        i + 1,
                        a.trim(),
                        b.trim(),
                        date,
                        res
                    ));
                }
            }
            // K 行：每次选择，只有**玩家亲手挑的**才算数。
            // AI 代选的不写进来 —— 否则客户端会显示「你已挑了 X（不能改）」，
            // 而服务端其实还允许改（详见 `decide_breaker_pick`）。
            let k: Vec<String> = (0..BREAKER_CHOICES)
                .map(|i| {
                    if ctx
                        .save_get_string(&format!("{BREAKER_SLOT_PREFIX}own{i}_{}", tag))
                        .is_some()
                    {
                        ctx.save_get_string(&format!("{BREAKER_SLOT_PREFIX}pick{i}_{}", tag))
                            .unwrap_or_default()
                    } else {
                        String::new()
                    }
                })
                .collect();
            out.push_str(&format!("K\t{}\n", k.join("\t")));
            // A 行：实际生效的对手（含代选）。面板用它扣掉「已被占」的候选。
            let a: Vec<String> = (0..BREAKER_CHOICES)
                .map(|i| {
                    ctx.save_get_string(&format!("{BREAKER_SLOT_PREFIX}pick{i}_{}", tag))
                        .unwrap_or_default()
                })
                .collect();
            out.push_str(&format!("A\t{}\n", a.join("\t")));
        }
    }
    if ctx.save_get_string(BREAKER_BOARD_KEY).as_deref() != Some(out.as_str()) {
        ctx.save_set_string(BREAKER_BOARD_KEY, &out);
    }
}

