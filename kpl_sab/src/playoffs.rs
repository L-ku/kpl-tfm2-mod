use crate::*;

// ============================ 统一季后赛（S+A 10 队，A5/A6 与 B 组淘汰） ============================
// 第三轮（45 场）全部打完后，按第三轮的 S/A 名次排季后赛：
//   S1-S4 → 胜者组；S5/S6 → 败者组第二轮；A1-A4 → 败者组第一轮；A5/A6 淘汰（11-12 名）。
// 胜者组第一轮败者 → 败者组第三轮；胜者组决赛败者 → 败者组决赛；胜者组冠军进总决赛。
// 引擎给每个 LeagueCompetition 固定 8 个季后赛 Match 槽（日期 = 4/16..5/3 共 8 天），
// 本 mod 接管 S 容器 8 槽 + A 容器前 7 槽（共 15 场，取消冗余的 3-4 名赛，与真实 KPL 一致）：
//   S 槽 0..7 = 胜者组R1a / 胜者组R1b / 败者组R2a / 胜者组R2 / 败者组R3a /
//               败者组R4(败者殿军) / 败者组决赛(败者季军) / 总决赛(冠亚军)
//   A 槽 0..6 = 败者组R1a / 败者组R1b / 败者组R2b / 9-10名 / 败者组R3b /
//               7-8名 / 5-6名  （A 槽 7 闲置，停放 2099 并从 A.playoffs 摘除）
// 依赖链保证上一轮总是早一天。A5/A6 不进季后赛（只排 11-12 名次，没有比赛）。
// 队伍引用：已知的真队写死 {"Normal":id}；上一轮没打完时写引擎自己的
// {"WinnerOf":mid} / {"LoserOf":mid}，每天 tick 都会重新算一遍（打完就换成真队）。
pub(crate) const UNIFIED_PLAYOFFS: bool = true;
/// 在总决赛开打前将 S 容器的 `playoffs` 8 槽按引擎模板语义重排（适配 0.8.0 种子双败与
/// 旧版双败），并临时写入 5-10 名 `standings` 顺序，使引擎原生结算 1-10 名奖金直接
/// 进入俱乐部 `FinanceReport.incomes (IncomeType::Prize)`，赛后立即恢复原 S 组积分表。
pub(crate) const ENCODE_S_RANKING: bool = true;
/// 仅清零 A组(TACC2) 与 B组(TACJ) 奖金表防重复发奖；S组(TACC) 同步为 KPL 10 档阶梯
/// 奖金表，由引擎原生写入收支明细；同时将年度总决赛(Champions) 提档。
pub(crate) const ZERO_AB_PRIZES: bool = true;
/// 季后赛 15 场全部打完后，按真实比赛结果（含 5-10 名排位赛）推一条
/// 「KPL 最终名次」新闻。
pub(crate) const PUSH_RANK_NEWS: bool = true;

/// v2.3.0：优先由引擎在 Day 7 总决赛后按 `TACC.prize_money`（10 档）原生发奖并写入
/// 财务收支明细（`native_prize_armed_{tag}` 武装），`pay_prizes` 负责推送人民币口径
/// 公告新闻；仅对旧档未武装且未发过奖的赛季走 `Team.total_balance` 兜底补发。
pub(crate) const PAY_PRIZES: bool = true;
/// KPL 1–10 名阶梯递减奖金（单位：亿韩元），索引 = 名次 - 1；第 11–18 名 = 0。
/// 合计 28.1 亿韩元（约 2433 万人民币），每一场排位赛均有明确奖金差。
pub(crate) const PRIZE_BY_RANK: [f64; 10] = [10.0, 5.0, 3.5, 2.5, 2.0, 1.5, 1.2, 1.0, 0.8, 0.6];
/// 年度总决赛（Champions）提档奖金（单位：亿韩元，前 5 档）：35 / 18 / 9 / 5 / 2.5。
pub(crate) const CHAMPIONS_PRIZE_MONEY: [f64; 5] = [35.0, 18.0, 9.0, 5.0, 2.5];
/// 发奖失败最多重试几次（每个管理 tick 一次）。全部到账或放弃后才推新闻。
pub(crate) const PRIZE_MAX_TRIES: usize = 8;

#[derive(Clone, Copy)]
pub(crate) enum PoSrc {
    Team(usize),
    Win(usize),
    Lose(usize),
}

/// 15 场 KPL 统一季后赛蓝图（索引 = 槽位顺序：S0,A0,S1,A1,...,S6,A6,S7），Win/Lose 指向蓝图索引。
/// 取消冗余的第 16 场 3-4 名赛：败者组决赛败者直接拿季军、败者组 R4 败者直接拿殿军。
pub(crate) fn po_plan(s: &[usize], a: &[usize]) -> Option<Vec<(PoSrc, PoSrc, &'static str)>> {
    if s.len() < 6 || a.len() < 6 {
        return None;
    }
    // 槽位顺序 = S0,A0,S1,A1,...；前四场刻意排成和引擎原生播种完全一致
    // （槽0=1v4、槽1=2v3），这样就算引擎在季后赛第一天重新按 CompetitionRank
    // 播种，改出来的对阵也和我们的相同。
    Some(vec![
        (PoSrc::Team(s[0]), PoSrc::Team(s[3]), "胜者组R1a S1vS4"),
        (PoSrc::Team(a[0]), PoSrc::Team(a[3]), "败者组R1a A1vA4"),
        (PoSrc::Team(s[1]), PoSrc::Team(s[2]), "胜者组R1b S2vS3"),
        (PoSrc::Team(a[1]), PoSrc::Team(a[2]), "败者组R1b A2vA3"),
        (PoSrc::Team(s[4]), PoSrc::Win(1), "败者组R2a S5vW(A1A4)"),
        (PoSrc::Team(s[5]), PoSrc::Win(3), "败者组R2b S6vW(A2A3)"),
        (PoSrc::Win(0), PoSrc::Win(2), "胜者组R2"),
        (PoSrc::Lose(1), PoSrc::Lose(3), "9-10名"),
        (PoSrc::Lose(0), PoSrc::Win(4), "败者组R3a"),
        (PoSrc::Lose(2), PoSrc::Win(5), "败者组R3b"),
        (PoSrc::Win(8), PoSrc::Win(9), "败者组R4"),
        (PoSrc::Lose(4), PoSrc::Lose(5), "7-8名"),
        (PoSrc::Win(10), PoSrc::Lose(6), "败者组决赛"),
        (PoSrc::Lose(8), PoSrc::Lose(9), "5-6名"),
        (PoSrc::Win(6), PoSrc::Win(12), "总决赛"),
    ])
}

pub(crate) fn comp_playoff_ids(ctx: &StableServerCtx<'_>, cid: usize) -> Option<Vec<usize>> {
    ctx.record_get_json(RecordKindV1::LeagueCompetition, cid, "playoffs")
        .map(|j| parse_ids(&j))
}

/// 统一季后赛是否已全部完赛（v2.3.0 15 场口径：slot 0..14 全 End）。
pub(crate) fn playoff_all_played(ctx: &StableServerCtx<'_>, po_mids: &[usize]) -> bool {
    po_mids.len() >= 15 && po_mids[..15].iter().all(|m| is_played(ctx, *m))
}

/// 按统一季后赛真实结果算出 1-10 名（A5/A6 不在表里 = 淘汰、11-12 名）。
///
/// 兼容两代口径：
/// - v2.3.0 15 场制：`[14]` 总决赛(1/2)、`[12]` 败决负者(3)、`[10]` 败者组R4负者(4)、
///   `[13]` 5-6 名、`[11]` 7-8 名、`[7]` 9-10 名；
/// - 历史旧档 16 场制：若 `po_mids[15]`（旧版 3-4 名赛）**已完赛**，保留该场胜负作为 3/4 名，
///   不篡改老存档历史赛季排名。
pub(crate) fn final_ranking(ctx: &StableServerCtx<'_>, po_mids: &[usize]) -> Option<Vec<usize>> {
    if po_mids.len() < 15 {
        return None;
    }
    let mut out = Vec::with_capacity(10);
    // 1-2 名：总决赛
    let (w1, _, _) = match_result(ctx, po_mids[14])?;
    let l2 = po_loser_of(ctx, po_mids[14])?;
    out.push(w1);
    out.push(l2);
    // 3-4 名：若历史旧档已打完第 16 场 3-4 名赛，则沿用该场；否则按标准双败取败决/R4 败者。
    if po_mids.len() >= 16 && is_played(ctx, po_mids[15]) {
        let (w3, _, _) = match_result(ctx, po_mids[15])?;
        let l4 = po_loser_of(ctx, po_mids[15])?;
        out.push(w3);
        out.push(l4);
    } else {
        let r3 = po_loser_of(ctx, po_mids[12])?;
        let r4 = po_loser_of(ctx, po_mids[10])?;
        out.push(r3);
        out.push(r4);
    }
    // 5-10 名：5-6、7-8、9-10 排位赛
    for mid in [po_mids[13], po_mids[11], po_mids[7]] {
        let (w, _, _) = match_result(ctx, mid)?;
        let l = po_loser_of(ctx, mid)?;
        out.push(w);
        out.push(l);
    }
    // 重复 = 引用没解析成真队（同一支队出现在两个名次），不能发奖。
    // ⚠️ 不能额外要求 `t > 0`：T1 的 team id 就是 0（实测 dump `#1 T1 (0)`）。
    let mut seen = HashSet::new();
    if !out.iter().all(|t| seen.insert(*t)) {
        return None;
    }
    Some(out)
}

/// 纯逻辑：将统一季后赛 `po_mids` 映射为引擎 S 容器 8 槽编码顺序。
///
/// - 0.8.0 种子双败（`seeded == true`）：引擎按 `slot7` 胜/负 = 1/2、`slot6` 负 = 3、
///   `slot5` 负 = 4、`slot0/slot1` 负 = 5/6（按 `standings` 顺序区分 5 与 6）。
/// - 旧版 6 队双败（`seeded == false`）：5/6 在 `slot2/slot3`，其余相同。
/// - 无论哪代引擎，`slot7` 恒为 `po_mids[14]`（总决赛），因此在 Day 7 总决赛开打前
///   提前排好也不会影响当天总决赛调度；且 5/6 名精确使用败者组 R3 两场（`po_mids[8/9]`），
///   它们的负者恰好是参加 5-6 名排位赛的两支队。
pub(crate) fn encode_s_playoffs_order(po_mids: &[usize], seeded: bool) -> [usize; 8] {
    if seeded {
        [
            po_mids[8],
            po_mids[9],
            po_mids[0],
            po_mids[2],
            po_mids[6],
            po_mids[10],
            po_mids[12],
            po_mids[14],
        ]
    } else {
        [
            po_mids[0],
            po_mids[2],
            po_mids[8],
            po_mids[9],
            po_mids[6],
            po_mids[10],
            po_mids[12],
            po_mids[14],
        ]
    }
}

/// Day 7 总决赛开打前（`po_mids[0..14]` 全完赛、`po_mids[14]` 未完赛）算出前 10 队列：
/// `[决赛队1, 决赛队2, 第3名, 第4名, 第5名, 第6名, 第7名, 第8名, 第9名, 第10名]`。
pub(crate) fn pre_final_top10(ctx: &StableServerCtx<'_>, po_mids: &[usize]) -> Option<[usize; 10]> {
    if po_mids.len() < 15 || !po_mids[..14].iter().all(|&m| is_played(ctx, m)) {
        return None;
    }
    let f1 = po_team(ctx, po_mids[14], "team1")?;
    let f2 = po_team(ctx, po_mids[14], "team2")?;
    let r3 = po_loser_of(ctx, po_mids[12])?;
    let r4 = po_loser_of(ctx, po_mids[10])?;
    let (r5, _, _) = match_result(ctx, po_mids[13])?;
    let r6 = po_loser_of(ctx, po_mids[13])?;
    let (r7, _, _) = match_result(ctx, po_mids[11])?;
    let r8 = po_loser_of(ctx, po_mids[11])?;
    let (r9, _, _) = match_result(ctx, po_mids[7])?;
    let r10 = po_loser_of(ctx, po_mids[7])?;
    let arr = [f1, f2, r3, r4, r5, r6, r7, r8, r9, r10];
    let mut seen = HashSet::new();
    if !arr.iter().all(|t| seen.insert(*t)) {
        return None;
    }
    Some(arr)
}

/// 纯逻辑：为 Day 7 原生结算构造临时 `S.standings` JSON。
///
/// 10 支真队按 `[决赛1, 决赛2, 3, 4, 5, 6, 7, 8, 9, 10]` 赋递减胜场 `20..=11`，
/// 保证引擎：① 在 5/6 名同档比较时严格将 5 名排在 6 名之前；② 取季后赛外剩余 4 队
/// 作为 7/8/9/10 名时与排位赛真实结果完全一致。总决赛后立即恢复备份。
pub(crate) fn build_temp_s_standings_json(top10: &[usize; 10]) -> String {
    let mut entries: Vec<(usize, i64)> = top10
        .iter()
        .enumerate()
        .map(|(i, &tid)| (tid, 20 - i as i64))
        .collect();
    entries.sort_by_key(|(tid, _)| *tid);
    let body = entries
        .into_iter()
        .map(|(tid, w)| {
            format!(
                "\"{}\":{{\"assist\":0,\"death\":0,\"kill\":0,\"lose\":0,\"set_lose\":0,\"set_win\":{},\"win\":{}}}",
                tid,
                w * 3,
                w
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    format!("{{{}}}", body)
}

/// 查容器的 `seeded_double_elimination` 开关（0.8.0 默认 true，0.6.5/旧档缺失时按 false）。
pub(crate) fn comp_is_seeded_de(ctx: &StableServerCtx<'_>, cid: usize) -> bool {
    ctx.record_get_json(RecordKindV1::LeagueCompetition, cid, "seeded_double_elimination")
        .map(|s| s.trim() == "true")
        .unwrap_or(false)
}


/// 把年总积分榜落盘给客户端。
///
/// 格式（制表符分隔，首行是版本标记）：
///   v1
///   <名次>\t<队伍 id>\t<总分>\t<春>\t<挑>\t<夏>\t<赛区>\n…
///
/// 队名和队徽由**客户端**自己查（客户端有 `team_name` / `record_get_string`），
/// 这里只送 id 和分数，免得队名里的制表符/换行破坏格式。
///
/// 内容没变就不写：存档键写一次会把存档标脏，客户端每条 tick 都会读它。
pub(crate) fn publish_annual_board(ctx: &mut StableServerCtx<'_>) {
    let mut trace = String::new();
    let table = annual_table(ctx, &mut trace);
    let mut out = String::from("v1\n");
    for (i, r) in table.iter().enumerate() {
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            i + 1,
            r.team,
            r.total(),
            r.spring,
            r.cup,
            r.summer,
            r.region
        ));
    }
    if ctx.save_get_string(ANNUAL_BOARD_KEY).as_deref() != Some(out.as_str()) {
        ctx.save_set_string(ANNUAL_BOARD_KEY, &out);
    }
}

/// 资格赛（擂台赛）两组积分的存档键（「综合赛制」面板年总页右侧）。
pub(crate) const QUAL_BOARD_KEY: &str = "kpl_qual_board";

/// 把大师组 / 精英组当前战绩落盘给客户端。
///
/// 格式（制表符分隔，首行版本 + 状态）：
///   v1\t<状态>
///   状态：`none` = 本届还没排（客户端显示「尚未开始」）/ `run` = 进行中 / `done` = 已定稿
///   <组>M|E\t<组内名次>\t<队伍 id>\t<胜>\t<负>\t<小局胜>\t<小局负>\n…
///
/// 和 `publish_annual_board` 一样：内容没变就不写存档（写一次会把存档标脏）。
pub(crate) fn publish_qual_board(ctx: &mut StableServerCtx<'_>) {
    // 找本届 tag：与 `maybe_qualification` 统一使用 `current_qual_tag`。
    let tag = current_qual_tag(ctx);

    let mut out = String::new();
    let mut body = String::new();
    let mut state = "none";
    if let Some(tag) = tag {
        if let Some(st) = qual_state(ctx, tag) {
            let results: Vec<Option<(usize, i64, i64)>> =
                st.mids.iter().map(|&m| match_result(ctx, m)).collect();
            state = if ctx
                .save_get_string(&format!("{QUAL_SLOT_PREFIX}final_{}", tag))
                .is_some()
            {
                "done"
            } else {
                "run"
            };
            // 未打完时也把已打的结果算进去 —— 面板要能看实时积分。
            let (mut mrec, mut erec) = qual_records(&st.masters, &st.elite, &st.pairs, &results);
            qual_sort(&mut mrec);
            qual_sort(&mut erec);
            for (i, r) in mrec.iter().enumerate() {
                body.push_str(&format!(
                    "M\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                    i + 1,
                    r.team,
                    r.wins,
                    r.losses,
                    r.set_win,
                    r.set_lose,
                    r.set_diff
                ));
            }
            for (i, r) in erec.iter().enumerate() {
                body.push_str(&format!(
                    "E\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                    i + 1,
                    r.team,
                    r.wins,
                    r.losses,
                    r.set_win,
                    r.set_lose,
                    r.set_diff
                ));
            }
        }
    }
    out.push_str(&format!("v2\t{}\n{}", state, body));
    if ctx.save_get_string(QUAL_BOARD_KEY).as_deref() != Some(out.as_str()) {
        ctx.save_set_string(QUAL_BOARD_KEY, &out);
    }
}

/// SAB 各组当前积分表的存档键（「综合赛制」面板的常规赛页）。
pub(crate) const SAB_BOARD_KEY: &str = "kpl_sab_board";

/// 统一季后赛结束后 `S.standings` 恢复版本标记：
/// - `"1"`（v2.4.0/v2.4.1）：S 组 6 队真实战绩 + A1–A4 以 0-0 填入后 4 席；一旦 A1–A4 打进
///   统一季后赛前 6，引擎 `comp_ranking(TACC)`（`0x14c2660`）在 rank 7..10 读到 `sorted_standings[6..10]`
///   会与前 6 名撞重并硬中断，只返回 6–9 队，进而引发 5/4 抽签东部挑战者杯少队（15 队）错乱；
/// - `"2"`（v2.4.2+）：按统一季后赛真实 1–10 名写入全部 10 支季后赛队（1–6 名胜场严格高于 7–10 名，
///   `sorted_standings[6..10]` 精确等于 7–10 名且与前 6 名零重叠），引擎 `comp_ranking(TACC)`
///   100% 返回完整 10 队，同时将 S 组真实第三轮常规赛战绩永久留存在 `po_s_r3_standings_{tag}` 供面板显示。
pub(crate) const S_STANDINGS_POST_PO_VER: &str = "2";

/// 纯逻辑：为统一季后赛完赛后的 `TACC.standings` 构造无撞重 10 队积分表。
///
/// - 保留全部 10 支季后赛参赛队（含 A 组队），确保 A 组夺冠/前名次仍正常计入奖杯柜与赞助结算；
/// - 按 `ranking[0..10]`（统一季后赛官方 1–10 名）赋予严格递减的 `win = 10..=1`、`lose = 0..=9`、
///   `set_win = win * 3`、`set_lose = lose * 3`（保留 `bak_json` 中已有的 `kill`/`death`/`assist` 等统计），
///   使引擎 `sorted_standings[0..6]` 恒为前 6 名、`sorted_standings[6..10]` 恒为 7–10 名且与
///   `TACC.playoffs` 前 6 名零重叠，彻底消除 `comp_ranking(TACC)` 撞重硬中断。
pub(crate) fn build_post_playoff_s_standings_json(bak_json: &str, ranking: &[usize]) -> Option<String> {
    if ranking.len() != 10 {
        return None;
    }
    let mut uniq = HashSet::with_capacity(10);
    if !ranking.iter().all(|&t| uniq.insert(t)) {
        return None;
    }
    let mut existing: HashMap<usize, Vec<(String, JVal)>> = HashMap::new();
    if let Some(JVal::Obj(entries)) = jval_parse(bak_json) {
        for (k, v) in entries {
            if let (Ok(tid), JVal::Obj(fields)) = (k.parse::<usize>(), v) {
                existing.insert(tid, fields);
            }
        }
    }
    let set_field = |fields: &mut Vec<(String, JVal)>, name: &str, val: i64| {
        if let Some((_, v)) = fields.iter_mut().find(|(k, _)| k == name) {
            *v = JVal::Int(val);
        } else {
            fields.push((name.to_string(), JVal::Int(val)));
        }
    };
    let mut rows: Vec<(usize, JVal)> = Vec::with_capacity(10);
    for (idx, &tid) in ranking.iter().enumerate() {
        let w = (10 - idx) as i64;
        let l = idx as i64;
        let mut fields = existing.remove(&tid).unwrap_or_else(|| {
            vec![
                ("assist".into(), JVal::Int(0)),
                ("death".into(), JVal::Int(0)),
                ("kill".into(), JVal::Int(0)),
                ("lose".into(), JVal::Int(0)),
                ("set_lose".into(), JVal::Int(0)),
                ("set_win".into(), JVal::Int(0)),
                ("win".into(), JVal::Int(0)),
            ]
        });
        set_field(&mut fields, "win", w);
        set_field(&mut fields, "lose", l);
        set_field(&mut fields, "set_win", w * 3);
        set_field(&mut fields, "set_lose", l * 3);
        fields.sort_by(|a, b| a.0.cmp(&b.0));
        rows.push((tid, JVal::Obj(fields)));
    }
    rows.sort_by_key(|(tid, _)| *tid);
    let out_entries: Vec<(String, JVal)> = rows
        .into_iter()
        .map(|(tid, v)| (tid.to_string(), v))
        .collect();
    Some(jval_to_string(&JVal::Obj(out_entries)))
}

/// 纯逻辑：Day 7 总决赛结束后恢复 `S.standings` 时，保留 S 组 6 支真队真实常规赛战绩，
/// 同时用季后赛 4 支 A 组战队（`a_top4`）替代 4 支挂名队填入后 4 席（仅在 `final_ranking` 不可用时作兜底）。
pub(crate) fn restore_s_standings_with_a_playoff_teams(
    bak_json: &str,
    a_top4: &[usize],
    fillers: &HashSet<usize>,
) -> String {
    let Some(JVal::Obj(entries)) = jval_parse(bak_json) else {
        return bak_json.to_string();
    };
    let mut kept: Vec<(usize, JVal)> = Vec::with_capacity(10);
    let mut present: HashSet<usize> = HashSet::with_capacity(10);
    for (k, v) in entries {
        if let Ok(tid) = k.parse::<usize>() {
            if fillers.contains(&tid) {
                continue;
            }
            if present.insert(tid) {
                kept.push((tid, v));
            }
        }
    }
    let zero_row = || {
        JVal::Obj(vec![
            ("assist".into(), JVal::Int(0)),
            ("death".into(), JVal::Int(0)),
            ("kill".into(), JVal::Int(0)),
            ("lose".into(), JVal::Int(0)),
            ("set_lose".into(), JVal::Int(0)),
            ("set_win".into(), JVal::Int(0)),
            ("win".into(), JVal::Int(0)),
        ])
    };
    for &atid in a_top4.iter().take(4) {
        if kept.len() >= 10 {
            break;
        }
        if present.insert(atid) {
            kept.push((atid, zero_row()));
        }
    }
    kept.sort_by_key(|(tid, _)| *tid);
    let out_entries: Vec<(String, JVal)> = kept
        .into_iter()
        .map(|(tid, v)| (tid.to_string(), v))
        .collect();
    jval_to_string(&JVal::Obj(out_entries))
}

/// 把 S/A/B 三组当前积分落盘给客户端。
///
/// 格式（制表符分隔，首行是版本标记 + 常规赛轮次 1/2/3）：
///   v2\t<round>
///   <组>\t<组内名次>\t<队伍 id>\t<胜>\t<负>\t<小局胜>\t<小局负>\n…
///   组 = S / A / B（客户端在 round == 1 时显示为「一组 / 二组 / 三组」）
///
/// 名次用 `standings_ranked`（真队优先 → 胜场 → set 差），和决定季后赛席位的
/// `po_plan` 是同一个口径 —— 否则面板上第 6 名和真正进季后赛的第 6 名可能不同，
/// 玩家会以为面板错了。挂名队（0-0 的 DSM/YTG…）不打季后赛，这里也不列。
/// Day 7 赛后 `S.standings` 会含 `A1..A4`（用于 A 组奖杯/赞助归属），此处严格按
/// `po_s_{tag}` 或排除 A 组队并上限 6 队过滤，绝不在 S 列重复显示 A 组队。
pub(crate) fn publish_sab_board(ctx: &mut StableServerCtx<'_>) {
    let mut round: usize = 3;
    let mut body = String::new();
    if let Some(c) = sab_comps(ctx).or_else(|| sab_comps_all(ctx)) {
        let mut min_played = usize::MAX;
        for cid in [c.s, c.a, c.b] {
            if let Some(v) = comp_mids(ctx, cid) {
                let end = v.len().min(45);
                min_played = min_played.min(rr_played(ctx, &v[..end]));
            }
        }
        let s_tag = comp_mids(ctx, c.s).and_then(|v| v.first().copied());
        let in_card_window = s_tag.map_or(false, |tag| {
            ctx.save_get_string(&format!("card_setup_{}", tag)).is_some()
                && ctx.save_get_string(&format!("card_done_{}", tag)).is_none()
        });
        round = if min_played == usize::MAX || min_played < RR_PER_ROUND {
            1
        } else if min_played < RR_PER_ROUND * 2 || in_card_window {
            2
        } else {
            3
        };
        // Day 7 总决赛前临时替换或赛后写入无撞重 10 队排名表时，优先从常规赛第三轮快照
        // (`po_s_r3_standings_{tag}` / `po_s_standings_bak_{tag}`) 恢复真实 S 组常规赛积分，避免面板抖动或失真。
        let s_bak_rows = s_tag
            .and_then(|tag| {
                ctx.save_get_string(&format!("po_s_r3_standings_{}", tag))
                    .or_else(|| ctx.save_get_string(&format!("po_s_standings_bak_{}", tag)))
            })
            .map(|j| {
                let mut rows = parse_standings(&j);
                let filler: HashMap<usize, bool> = rows
                    .iter()
                    .map(|r| (r.team, seat_of(ctx, r.team) == Seat::Filler12))
                    .collect();
                rank_rows(&mut rows, &filler);
                rows
            });
        // 季后赛快照里的真实 6 支 S 组队（Day 7 后 S.standings 含 A1..A4，靠它严格限定 S 列只显示 S6）。
        let s_po_allow: Option<HashSet<usize>> = s_tag
            .and_then(|tag| save_id_list(ctx, &format!("po_s_{}", tag)))
            .map(|ids| {
                ids.into_iter()
                    .filter(|&t| seat_of(ctx, t) != Seat::Filler12)
                    .take(6)
                    .collect::<HashSet<_>>()
            })
            .filter(|s| s.len() == 6);
        let a_rows = standings_ranked(ctx, c.a);
        let a_real_set: HashSet<usize> = a_rows
            .iter()
            .map(|r| r.team)
            .filter(|&t| seat_of(ctx, t) != Seat::Filler12)
            .collect();
        for (tag, cid) in [("S", c.s), ("A", c.a), ("B", c.b)] {
            let rows = if in_card_window {
                let cid_tag = comp_mids(ctx, cid).and_then(|v| v.first().copied());
                let from_snap = cid_tag
                    .and_then(|t| ctx.save_get_string(&format!("rr_standings_{}_2", t)))
                    .map(|j| {
                        let mut rows = parse_standings(&j);
                        let filler: HashMap<usize, bool> = rows
                            .iter()
                            .map(|r| (r.team, seat_of(ctx, r.team) == Seat::Filler12))
                            .collect();
                        rank_rows(&mut rows, &filler);
                        rows
                    })
                    .filter(|v| {
                        v.iter()
                            .filter(|r| seat_of(ctx, r.team) != Seat::Filler12)
                            .count()
                            >= 6
                    });
                from_snap
                    .or_else(|| {
                        saved_rank(ctx, cid, 2).map(|ids| {
                            ids.into_iter()
                                .take(6)
                                .map(|team| StandRow {
                                    team,
                                    win: 0,
                                    lose: 0,
                                    set_win: 0,
                                    set_lose: 0,
                                })
                                .collect::<Vec<_>>()
                        })
                    })
                    .unwrap_or_else(|| standings_ranked(ctx, cid))
            } else if tag == "S" {
                s_bak_rows.clone().unwrap_or_else(|| standings_ranked(ctx, cid))
            } else if tag == "A" {
                a_rows.clone()
            } else {
                standings_ranked(ctx, cid)
            };
            let mut rank = 0;
            for r in rows {
                if seat_of(ctx, r.team) == Seat::Filler12 {
                    continue; // 挂名队不进榜（和 po_plan 取前 6 的口径一致）
                }
                if !in_card_window && tag == "S" {
                    if let Some(ref allow) = s_po_allow {
                        if !allow.contains(&r.team) {
                            continue;
                        }
                    } else if a_real_set.contains(&r.team) {
                        continue;
                    }
                    if rank >= 6 {
                        break;
                    }
                } else if in_card_window && rank >= 6 {
                    break;
                }
                rank += 1;
                body.push_str(&format!(
                    "{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                    tag, rank, r.team, r.win, r.lose, r.set_win, r.set_lose
                ));
            }
        }
    }
    let out = format!("v2\t{}\n{}", round, body);
    if ctx.save_get_string(SAB_BOARD_KEY).as_deref() != Some(out.as_str()) {
        ctx.save_set_string(SAB_BOARD_KEY, &out);
    }
}

/// 找当年 "Masters" 这个 Tournament 下已 finalize 的 TournamentCompetition。
/// 按当前赛季年份隔离，防止新一年春季赛刚打完时误把去年大师赛积分算进今年年总榜。
pub(crate) fn find_masters_comp(ctx: &StableServerCtx<'_>) -> Option<usize> {
    let want_year = current_season_year(ctx);
    for tid in ctx.record_ids(RecordKindV1::Tournament) {
        if ctx
            .record_get_string(RecordKindV1::Tournament, tid, "name")
            .as_deref()
            != Some("Masters")
        {
            continue;
        }
        let Some(j) = ctx.record_get_json(RecordKindV1::Tournament, tid, "competitions") else {
            continue;
        };
        let mut best: Option<usize> = None;
        for cid in parse_ids(&j) {
            let fin = ctx
                .record_get_json(RecordKindV1::TournamentCompetition, cid, "finalized")
                .map(|s| s.trim() == "true")
                .unwrap_or(false);
            if !fin {
                continue;
            }
            if let (Some(ref wy), Some(day)) = (&want_year, comp_first_day(ctx, cid)) {
                if !day.starts_with(wy.as_str()) {
                    continue;
                }
            }
            best = Some(best.map_or(cid, |b: usize| b.max(cid)));
        }
        if let Some(b) = best {
            return Some(b);
        }
    }
    None
}

/// 奖金结算公告与旧档兜底：
/// - 新流程（`native_prize_armed_{tag}` 已武装）：Day 7 总决赛结束时引擎已按 `TACC.prize_money`
///   （10 档阶梯表）原生给 1-10 名加余额并写入 `FinanceReport.incomes (IncomeType::Prize)`；
///   此处绝不重复改 `total_balance`，只推送清晰的人民币口径明细新闻并标记 `prize_paid_{tag}="native"`。
/// - 旧档/异常兜底（未武装且未发过奖）：沿用回读校验路径直接补发 `Team.total_balance`。
pub(crate) fn pay_prizes(ctx: &mut StableServerCtx<'_>, po_mids: &[usize], tag: usize) {
    let key = format!("prize_paid_{}", tag);
    if ctx.save_get_string(&key).is_some() {
        return;
    }
    let Some(ranking) = final_ranking(ctx, po_mids) else {
        return;
    };
    let prize_summary = format!(
        "阶梯口径（人民币）：1 名 {} 万、2 名 {} 万、3 名 {} 万、4 名 {} 万、5 名 {} 万、\
         6 名 {} 万、7 名 {} 万、8 名 {} 万、9 名 {} 万、10 名 {} 万；11–18 名不发奖金。",
        yi_to_wan(PRIZE_BY_RANK[0]),
        yi_to_wan(PRIZE_BY_RANK[1]),
        yi_to_wan(PRIZE_BY_RANK[2]),
        yi_to_wan(PRIZE_BY_RANK[3]),
        yi_to_wan(PRIZE_BY_RANK[4]),
        yi_to_wan(PRIZE_BY_RANK[5]),
        yi_to_wan(PRIZE_BY_RANK[6]),
        yi_to_wan(PRIZE_BY_RANK[7]),
        yi_to_wan(PRIZE_BY_RANK[8]),
        yi_to_wan(PRIZE_BY_RANK[9]),
    );
    // 原生通道已武装：引擎已完成 1-10 名原生发奖并记入财务「奖金收入」明细，只发明细公告不重复加钱。
    if ctx
        .save_get_string(&format!("native_prize_armed_{}", tag))
        .is_some()
    {
        let mut lines = String::new();
        for (i, &t) in ranking.iter().enumerate() {
            let amount = PRIZE_BY_RANK.get(i).copied().unwrap_or(0.0);
            lines.push_str(&format!(
                "{}. {}：+{} 万元\n",
                i + 1,
                team_name(ctx, t),
                yi_to_wan(amount)
            ));
        }
        let content = format!(
            "KPL 赛季奖金已由联赛原生结算并计入俱乐部财务「奖金收入」明细：\n{}\n{}",
            lines, prize_summary
        );
        for &tid in &all_real_kpl_team_ids(ctx) {
            ctx.news_push(tid, "KPL 奖金发放", &content, "KPL");
        }
        ctx.save_set_string(&key, "native");
        return;
    }

    // 失败重试：写记录偶尔会失败（比如赛季末引擎正在重建 Team 表）。最多试
    // `PRIZE_MAX_TRIES` 次，免得每个 tick 都重试、每次重试都推一条新闻。
    let try_key = format!("prize_try_{}", tag);
    let tries: usize = ctx
        .save_get_string(&try_key)
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0);
    if tries >= PRIZE_MAX_TRIES {
        return;
    }
    // ⚠️ 重试不能重复发：已到账的队 id 逐个记进 `prize_done_{tag}`，重试时跳过。
    let done_key = format!("prize_done_{}", tag);
    let mut paid: HashSet<usize> = ctx
        .save_get_string(&done_key)
        .map(|s| {
            s.split(',')
                .filter_map(|x| x.trim().parse().ok())
                .collect()
        })
        .unwrap_or_default();
    let mut lines = String::new();
    let mut failed = 0usize;
    for (i, &t) in ranking.iter().enumerate() {
        let amount = PRIZE_BY_RANK.get(i).copied().unwrap_or(0.0);
        if paid.contains(&t) {
            lines.push_str(&format!(
                "{}. {}：+{} 万元\n",
                i + 1,
                team_name(ctx, t),
                yi_to_wan(amount)
            ));
            continue;
        }
        let before = ctx.team_get_json(t, "total_balance");
        let after = before.as_deref().and_then(|b| add_amount(b, amount));
        let ok = match (&after, before.as_deref()) {
            (Some(a), Some(b)) => {
                let wrote = ctx.team_set_json(t, "total_balance", a);
                let expect = add_amount(b, amount);
                let got = ctx.team_get_json(t, "total_balance");
                let same = match (&expect, &got) {
                    (Some(e), Some(g)) => {
                        let (x, y) = (e.parse::<f64>(), g.trim().parse::<f64>());
                        matches!((x, y), (Ok(x), Ok(y)) if (x - y).abs() < 1e-6)
                    }
                    _ => false,
                };
                if wrote && same {
                    cache_invalidate(RecordKindV1::Team, t);
                    paid.insert(t);
                }
                wrote && same
            }
            _ => false,
        };
        if ok {
            let bal_wan = ctx
                .team_get_json(t, "total_balance")
                .and_then(|s| s.trim().parse::<f64>().ok())
                .map(internal_to_wan);
            let bal_txt = match bal_wan {
                Some(w) => format!("{w} 万元"),
                None => "?".into(),
            };
            lines.push_str(&format!(
                "{}. {}：+{} 万元（余额 {}）\n",
                i + 1,
                team_name(ctx, t),
                yi_to_wan(amount),
                bal_txt
            ));
        } else {
            failed += 1;
            let raw = before
                .map(|b| b.trim().to_string())
                .unwrap_or_else(|| "读取失败".into());
            lines.push_str(&format!(
                "{}. {}：应发 {} 万元，未到账（资金字段原值={}）\n",
                i + 1,
                team_name(ctx, t),
                yi_to_wan(amount),
                raw
            ));
        }
    }
    let give_up = failed > 0 && tries + 1 >= PRIZE_MAX_TRIES;
    if failed == 0 || give_up {
        let mut content = format!(
            "KPL 赛季奖金已发放（旧档兜底按最终名次补发）：\n{}\n{}",
            lines, prize_summary
        );
        if failed > 0 {
            content.push_str(&format!(
                "\n⚠️ 其中 {} 支球队的资金记录读/写失败，重试 {} 次后仍未到账。",
                failed,
                tries + 1
            ));
        }
        for &tid in &all_real_kpl_team_ids(ctx) {
            ctx.news_push(tid, "KPL 奖金发放", &content, "KPL");
        }
        ctx.save_set_string(&key, "1");
        let ids: Vec<String> = paid.iter().map(|x| x.to_string()).collect();
        ctx.save_set_string(&done_key, &ids.join(","));
    } else {
        let ids: Vec<String> = paid.iter().map(|x| x.to_string()).collect();
        ctx.save_set_string(&done_key, &ids.join(","));
        ctx.save_set_string(&try_key, &(tries + 1).to_string());
    }
}

/// 「当前余额 + 奖金（亿）」。
/// `Team.total_balance` 实测恒为原始内部韩元单位（1 亿 = `1e8`，如 LGD 8,400,965,107.58）。
/// v2.3.0 修复旧版 `|v| < 1e6` 误按 `1.0` 缩放导致濒临破产/负余额俱乐部少发 `1e8` 倍的缺陷：
/// 统一固定按 `1e8` 换算。保留整数/浮点字面量风格。
pub(crate) fn add_amount(cur: &str, amount: f64) -> Option<String> {
    let t = cur.trim();
    let v: f64 = t.parse().ok()?;
    let delta = amount * 1.0e8;
    let sum = v + delta;
    Some(if t.contains('.') || delta.fract() != 0.0 {
        format!("{}", sum)
    } else {
        format!("{}", sum.round() as i64)
    })
}

/// 内部单位 → 人民币汇率（1 CNY = 多少内部单位）。
///
/// ⚠️ 口径来源（用户 2026-11-30 给出界面值反推）：LGD 存档 `total_balance`
/// = 8,400,965,107.58，游戏界面（`config/game/view.json` 里 `currency=CNY`，
/// 中文单位「万」）显示 7274 万。72740000 / 8400965107.58 = 115.493059。
/// **汇率表实体未在 exe/bundle 里定位到**（搜 f64/f32 只命中压缩数据噪声），
/// 所以这里只是「按用户看到的值反推」的常数，不是从游戏里读出来的。
/// 若将来界面对不上，先怀疑这个常数。
pub(crate) const CNY_PER_INTERNAL: f64 = 115.49;

/// 内部单位金额 → 人民币「万元」整数（新闻显示用；取整）。
/// 只用于**显示**，写入存档的仍是内部单位（见 `add_amount`）。
pub(crate) fn internal_to_wan(internal: f64) -> i64 {
    (internal / CNY_PER_INTERNAL / 1.0e4).round() as i64
}

/// 「多少亿（内部单位）」→ 人民币万元整数，直接给新闻口径用。
pub(crate) fn yi_to_wan(yi: f64) -> i64 {
    internal_to_wan(yi * 1.0e8)
}

/// 改写某个 competition 的 playoffs 数组（只在内容不同时写）。
pub(crate) fn set_comp_playoffs(ctx: &mut StableServerCtx<'_>, cid: usize, ids: &[usize]) -> bool {
    let want = format!(
        "[{}]",
        ids.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(",")
    );
    let cur = ctx
        .record_get_json(RecordKindV1::LeagueCompetition, cid, "playoffs")
        .unwrap_or_default();
    if cur.trim() == want {
        return false;
    }
    rec_set_json(ctx, RecordKindV1::LeagueCompetition, cid, "playoffs", &want)
}

pub(crate) fn po_loser_of(ctx: &StableServerCtx<'_>, mid: usize) -> Option<usize> {
    let (w, _, _) = match_result(ctx, mid)?;
    let x = match_team(ctx, mid, "team1")?;
    let y = match_team(ctx, mid, "team2")?;
    if w == x {
        Some(y)
    } else if w == y {
        Some(x)
    } else {
        None
    }
}

pub(crate) fn po_ref_json(ctx: &StableServerCtx<'_>, src: PoSrc, mids: &[usize]) -> String {
    match src {
        PoSrc::Team(t) => format!("{{\"Normal\":{}}}", t),
        PoSrc::Win(i) => match match_result(ctx, mids[i]) {
            Some((w, _, _)) => format!("{{\"Normal\":{}}}", w),
            None => format!("{{\"WinnerOf\":{}}}", mids[i]),
        },
        PoSrc::Lose(i) => match po_loser_of(ctx, mids[i]) {
            Some(l) => format!("{{\"Normal\":{}}}", l),
            None => format!("{{\"LoserOf\":{}}}", mids[i]),
        },
    }
}

pub(crate) fn save_id_list(ctx: &StableServerCtx<'_>, key: &str) -> Option<Vec<usize>> {
    let s = ctx.save_get_string(key)?;
    let v: Vec<usize> = s
        .split(',')
        .filter_map(|x| x.trim().parse::<usize>().ok())
        .collect();
    (!v.is_empty()).then_some(v)
}

/// S组 / A组 / B组 是同一级联赛（KPL 的三个分组，不是一二级）。
/// `League.division` 决定引擎怎么看一个联赛：
///   0 = 一级联赛 → 有「一级联赛」赞助加成（first_division_bonus_bp）、
///       可签 first_division_only 的赞助商、经理董事会按保级评估；
///   1 = 二级联赛 → 与同赛区 div0 组成升降级对，赛季末打 BO5 升降级赛，
///       输的一方打「降级」标签、拿不到一级加成。
/// 原始 data_setting 里 TACC(一组/S) = div0、TACC2(二组/A) = div1，于是引擎把
/// S→A 当成真降级，给出升降级赛新闻、降级履历和赞助惩罚。
/// 这里把 TACC2 强制改回 div0（A 组也是顶级联赛），S/A/B 三组同级；
/// **2026-12-16 用户拍板「给原生关掉」**：TACJ2(K甲) 也压成 div0，于是同赛区
/// (region5) 不再有 div0↔div1 的升降级对，引擎原生的 B↔K甲 升降级被关掉 ——
/// 进 KPL 只能走 mod 自己的席位赛（`maybe_seat_tournament`）。
/// 幂等：只在不一致时写。旧存档读进来也会在第一个 tick 被纠正。
pub(crate) const SAME_TIER_SAB: bool = true;

/// S/A/B/K甲 同级（全 div0）：把各组联赛的 `division` 维持在期望值。
pub(crate) fn enforce_same_tier(ctx: &mut StableServerCtx<'_>) {
    if !SAME_TIER_SAB {
        return;
    }
    // 实测 2026-11-28：division 只可能被**赛季重建**改回 div1，不存在「打一场
    // 就变」的可能。而本函数被挂在每帧的 `before_management_tick` 上，每帧读
    // 3 个 League 的 division 纯属白烧 FFI。改成本 tick 只做一次（缓存跟着
    // `cache_clear` 失效，赛季滚动那帧会重算）。
    if lock_played().tier_enforced {
        return;
    }
    lock_played().tier_enforced = true;
    for name in ["TACC", "TACC2", "TACJ", "TACJ2"] {
        let Some(lid) = league_id_by_name(ctx, name) else {
            continue;
        };
        let want = "0";
        let cur = ctx
            .record_get_json(RecordKindV1::League, lid, "division")
            .unwrap_or_default();
        if cur.trim() != want {
            rec_set_json(ctx, RecordKindV1::League, lid, "division", want);
        }
    }
    // 旧存档里可能已经排好了「S组后2 vs A组前2」的升降级赛。已经开打的保留
    // （不能抹掉战绩），一场未打的直接撤掉 —— 两组同级后本来就不该有这一轮。
    cancel_stale_promotion(ctx);
}

/// 清掉还没开打的 `promotion_series`（S / A / B / K甲 四个 CN 容器都清）。
/// 2026-12-16 用户拍板「给原生关掉」：TACJ(B) 与 TACJ2(K甲) 都压成 div0 之后
/// 四个联赛同级，任何升降级赛都不该存在。以前只清 S/A，B↔K甲 的保留；现在一并清。
/// 幂等：空数组就跳过；已开打的也跳过（不能抹掉战绩）。
/// 清空的同时把两场附加赛的日期推到 2099 并标 `promotion_series_finalized`：
/// 数组空了以后引擎不该再去索引它，日期推走则避免它们被当成欠赛补打。
pub(crate) fn cancel_stale_promotion(ctx: &mut StableServerCtx<'_>) {
    let mut cands: Vec<usize> = Vec::new();
    if let Some(c) = sab_comps(ctx).or_else(|| sab_comps_all(ctx)) {
        cands.extend([c.s, c.a, c.b]);
    }
    // K甲(TACJ2) 不在 `SabComps` 里，按联赛名从 CN 容器里找（含已 finalize 的）。
    for cid in cn_d1_comps(ctx, false).into_iter().chain(cn_d1_comps(ctx, true).into_iter()) {
        if matches!(
            comp_league_name(ctx, cid).as_deref(),
            Some("TACJ2") | Some("TACJ") | Some("TACC") | Some("TACC2")
        ) && !cands.contains(&cid)
        {
            cands.push(cid);
        }
    }
    for cid in cands {
        let Some(j) =
            ctx.record_get_json(RecordKindV1::LeagueCompetition, cid, "promotion_series")
        else {
            continue;
        };
        let ids = parse_ids(&j);
        if ids.is_empty() {
            continue;
        }
        if ids.iter().any(|m| is_played(ctx, *m)) {
            continue;
        }
        rec_set_json(ctx, RecordKindV1::LeagueCompetition, cid, "promotion_series", "[]");
        rec_set_json(ctx,
            RecordKindV1::LeagueCompetition,
            cid,
            "promotion_series_finalized",
            "true",
        );
        for mid in ids {
            let d = match_date(ctx, mid);
            if !d.starts_with("2099") && !d.is_empty() {
                park_unplayed_match(ctx, mid);
            }
        }
    }
}

/// 纯逻辑：给定当前 `prize_money` JSON，返回调用方应写入的全零表；`None` = 无需写。
///
/// 长度跟着**当前数组实际档数**走：0.8.0 起一级联赛是 10 档、次级联赛仍是 5 档
/// （`data_setting` 实测），写死 5 个 0 会静默截断/改错档数；`"[]"`/读不到也只是
/// 恰好没东西可清。
pub(crate) fn zero_prize_json(cur: &str) -> Option<String> {
    let t = cur.trim();
    let inner = t.strip_prefix('[').and_then(|x| x.strip_suffix(']'))?;
    let mut n = 0usize;
    let mut any_nonzero = false;
    for part in inner.split(',') {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        n += 1;
        if p.parse::<f64>().map_or(true, |v| v != 0.0) {
            any_nonzero = true;
        }
    }
    if n == 0 || !any_nonzero {
        return None;
    }
    let mut out = String::from("[");
    for i in 0..n {
        if i > 0 {
            out.push(',');
        }
        out.push_str("0.0");
    }
    out.push(']');
    Some(out)
}

/// 纯逻辑：把奖金数组格式化为 JSON（保留一位小数，便于与原版 JSON 兼容）。
pub(crate) fn format_prize_json(vals: &[f64]) -> String {
    let body = vals
        .iter()
        .map(|v| format!("{:.1}", v))
        .collect::<Vec<_>>()
        .join(",");
    format!("[{}]", body)
}

/// 纯逻辑：比较当前 JSON 奖金表是否与目标切片数值一致（忽略 `10` 与 `10.0` 字面差异）。
pub(crate) fn prize_json_matches(cur: &str, want: &[f64]) -> bool {
    let t = cur.trim();
    let Some(inner) = t.strip_prefix('[').and_then(|x| x.strip_suffix(']')) else {
        return false;
    };
    let parsed: Vec<f64> = inner
        .split(',')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .filter_map(|p| p.parse::<f64>().ok())
        .collect();
    if parsed.len() != want.len() {
        return false;
    }
    parsed
        .iter()
        .zip(want.iter())
        .all(|(a, b)| (a - b).abs() < 1e-6)
}

/// 同步 KPL 与年度总决赛奖金表（幂等 + 跨 tick 缓存，旧档自动升级）：
/// - `TACC`（S 组）：写入 KPL 1–10 名阶梯递减奖金表（原生进 `FinanceReport.incomes`）；
/// - `TACC2`（A 组）/ `TACJ`（B 组）：清零防重复发奖（`TACJ2` K甲 保留原版奖金）；
/// - `Tournament("Champions")`（年度总决赛）：若本年年总尚未 `finalized`，同步提档至
///   `[35.0, 18.0, 9.0, 5.0, 2.5]` 亿韩元（`Masters` 保持原档）。
pub(crate) fn zero_ab_prizes(ctx: &mut StableServerCtx<'_>) {
    if !ZERO_AB_PRIZES {
        return;
    }
    if lock_played().prizes_zeroed {
        return;
    }
    let mut touched_any = false;
    // 1) TACC (S 组) 写入 10 档阶梯递减奖金表
    if let Some(s_lid) = league_id_by_name(ctx, "TACC") {
        touched_any = true;
        let cur = ctx
            .record_get_json(RecordKindV1::League, s_lid, "prize_money")
            .unwrap_or_default();
        if !prize_json_matches(&cur, &PRIZE_BY_RANK) {
            let want = format_prize_json(&PRIZE_BY_RANK);
            rec_set_json(ctx, RecordKindV1::League, s_lid, "prize_money", &want);
        }
    }
    // 2) TACC2 (A 组) 与 TACJ (B 组) 清零防重复发奖
    for name in ["TACJ", "TACC2"] {
        let Some(lid) = league_id_by_name(ctx, name) else {
            continue;
        };
        touched_any = true;
        let cur = ctx
            .record_get_json(RecordKindV1::League, lid, "prize_money")
            .unwrap_or_default();
        if let Some(zero) = zero_prize_json(&cur) {
            rec_set_json(ctx, RecordKindV1::League, lid, "prize_money", &zero);
        }
    }
    // 3) 年度总决赛（Champions）奖金提档（仅在当前年份尚无已完结年总容器时同步，保护历史）
    if let Some(champ_tid) = find_champions_tournament(ctx) {
        touched_any = true;
        let cur_year = current_season_year(ctx);
        let cur_year_finalized = current_season_champions_comps(ctx, cur_year.as_deref())
            .iter()
            .any(|&cid| {
                ctx.record_get_json(RecordKindV1::TournamentCompetition, cid, "finalized")
                    .map(|s| s.trim() == "true")
                    .unwrap_or(false)
            });
        if !cur_year_finalized {
            let cur = ctx
                .record_get_json(RecordKindV1::Tournament, champ_tid, "prize_money")
                .unwrap_or_default();
            if !prize_json_matches(&cur, &CHAMPIONS_PRIZE_MONEY) {
                let want = format_prize_json(&CHAMPIONS_PRIZE_MONEY);
                rec_set_json(
                    ctx,
                    RecordKindV1::Tournament,
                    champ_tid,
                    "prize_money",
                    &want,
                );
            }
        }
    }
    if touched_any {
        lock_played().prizes_zeroed = true;
    }
}

/// 完整 16 场季后赛赛程的落盘键（mod 存档命名空间，客户端面板读它）。
/// 每行一场，'\t' 分隔：`日期 \t 轮次名 \t team1 \t 比分1 \t 比分2 \t team2`。
/// 顺序 = 8 个季后赛日 × 2 场（S 容器槽 k + A 容器槽 k），和比赛日期一一对应。
/// 未确定的一方写 0，未打完的比分写 -1（都是客户端能识别的哨兵）。
pub(crate) const PO_BOARD_KEY: &str = "kpl_po_board";

/// 15 个槽位在面板/新闻里显示的轮次名（和 po_plan 的槽序一一对应）。
pub(crate) const PO_ROUND_CN: [&str; 15] = [
    "胜者组 R1", "败者组 R1", "胜者组 R1", "败者组 R1",
    "败者组 R2", "败者组 R2", "胜者组 R2", "9-10 名",
    "败者组 R3", "败者组 R3", "败者组 R4", "7-8 名",
    "败者组决赛", "5-6 名", "总决赛",
];

pub(crate) fn po_day(ctx: &StableServerCtx<'_>, mid: usize) -> String {
    match_date(ctx, mid)
}

/// Match.date（per-tick 缓存）：季后赛面板 16 个槽位、新闻每一行都要读。
pub(crate) fn match_date(ctx: &StableServerCtx<'_>, mid: usize) -> String {
    if let Some(v) = lock_tick().match_date.get(&mid).cloned() {
        return v;
    }
    let v = ctx
        .record_get_string(RecordKindV1::Match, mid, "date")
        .unwrap_or_default();
    lock_tick().match_date.insert(mid, v.clone());
    v
}

/// 比赛日期显示成 `M/D`；带时刻的（面板用）显示成 `M/D HH:MM`。
pub(crate) fn po_md(d: &str) -> String {
    if d.len() < 10 {
        return d.to_string();
    }
    let day = format!(
        "{}/{}",
        d[5..7].trim_start_matches('0'),
        d[8..10].trim_start_matches('0')
    );
    match d.get(11..16) {
        Some(t) if t.len() == 5 && t.as_bytes()[2] == b':' => format!("{day} {t}"),
        _ => day,
    }
}

/// 只有写成 `{"Normal":队id}` 才算已确定的队伍。`{"WinnerOf":N}` /
/// `{"LoserOf":N}` 里的 N 是**比赛 id**，`match_team`（用宽松的 parse_ids）
/// 会把它们当成队 id，显示出来就是错的，这里必须排除。
pub(crate) fn po_team(ctx: &StableServerCtx<'_>, mid: usize, field: &str) -> Option<usize> {
    let j = match_side(ctx, mid, field)?;
    let p = j.find("\"Normal\"")?;
    parse_ids(&j[p..]).first().copied()
}

/// 生成「日期 + 轮次 + 双方 + 比分」的一行。未定 = 待定，未打 = 不写比分。
pub(crate) fn po_line(ctx: &StableServerCtx<'_>, mid: usize, label: &str, with_score: bool) -> String {
    let side = |f: &str| match po_team(ctx, mid, f) {
        Some(id) => team_name(ctx, id),
        None => "待定".to_string(),
    };
    let (a, b) = (side("team1"), side("team2"));
    let md = po_md(&po_day(ctx, mid));
    match (with_score, match_result(ctx, mid)) {
        (true, Some((_, s1, s2))) => format!("{} {} {} {}:{} {}", md, label, a, s1, s2, b),
        _ => format!("{} {} {} vs {}", md, label, a, b),
    }
}

/// 赛季开始（读档 / 赛季滚动）时清掉上一届的赛程面板数据，避免常规赛期间
/// 「季后赛」面板还挂着上赛季的 16 场对阵。真正开季后 maybe_playoffs 会重新写入。
pub(crate) fn clear_po_board(ctx: &mut StableServerCtx<'_>) {
    if ctx.save_contains_key(PO_BOARD_KEY) {
        ctx.save_remove_key(PO_BOARD_KEY);
    }
}

/// 把完整 15 场赛程写进存档（客户端面板的数据源）；若历史旧档已打完第 16 场 3-4 名赛，一并保留。
/// 幂等：内容没变就不写。
pub(crate) fn publish_po_board(
    ctx: &mut StableServerCtx<'_>,
    po_mids: &[usize],
    plan: &[(PoSrc, PoSrc, &'static str)],
) {
    let mut out = String::from("v1\n");
    let push_row = |out: &mut String, mid: usize, label: &str| {
        let t = |f: &str| {
            po_team(ctx, mid, f)
                .map(|id| id.to_string())
                .unwrap_or_default()
        };
        let (s1, s2) = match match_result(ctx, mid) {
            Some((_, a, b)) => (a, b),
            None => (-1, -1),
        };
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\t{}\n",
            po_day(ctx, mid),
            label,
            t("team1"),
            t("team2"),
            s1,
            s2
        ));
    };
    for slot in 0..plan.len().min(po_mids.len()) {
        push_row(&mut out, po_mids[slot], plan[slot].2);
    }
    if po_mids.len() >= 16 && is_played(ctx, po_mids[15]) {
        push_row(&mut out, po_mids[15], "3-4名");
    }
    if ctx.save_get_string(PO_BOARD_KEY).as_deref() != Some(out.as_str()) {
        ctx.save_set_string(PO_BOARD_KEY, &out);
    }
}

/// 每个季后赛日完赛后推一条战报（Day 0..6 每日 2 场，Day 7 总决赛 1 场，共 8 天最多 8 条）。
/// 只在装好本版之后新打完的日子推送；旧存档里已经打完的历史日不补发。
pub(crate) fn push_po_day_news(
    ctx: &mut StableServerCtx<'_>,
    tag: usize,
    po_mids: &[usize],
    plan: &[(PoSrc, PoSrc, &'static str)],
) {
    let day_done = |ctx: &StableServerCtx<'_>, k: usize| -> bool {
        if k < 7 {
            is_played(ctx, po_mids[2 * k]) && is_played(ctx, po_mids[2 * k + 1])
        } else {
            is_played(ctx, po_mids[14])
        }
    };
    let init_key = format!("po_day_init_{}", tag);
    let baseline = ctx.save_get_string(&init_key).is_none();
    if baseline {
        for k in 0..8 {
            if day_done(ctx, k) {
                ctx.save_set_string(&format!("po_day_{}_{}", tag, k), "old");
            }
        }
        ctx.save_set_string(&init_key, "1");
    }
    for k in 0..8 {
        if !day_done(ctx, k) {
            break; // 日期是顺序推进的，本日没打完，后面的更没打完
        }
        let key = format!("po_day_{}_{}", tag, k);
        if ctx.save_get_string(&key).is_some() {
            continue;
        }
        let content = if k < 7 {
            let (m1, m2) = (po_mids[2 * k], po_mids[2 * k + 1]);
            format!(
                "KPL 季后赛战报（{}）：\n{}\n{}\n完整 15 场对阵与实时比分：底部栏「综合赛制」按钮。",
                po_day(ctx, m1),
                po_line(ctx, m1, plan[2 * k].2, true),
                po_line(ctx, m2, plan[2 * k + 1].2, true),
            )
        } else {
            let m1 = po_mids[14];
            format!(
                "KPL 总决赛战报（{}）：\n{}\n完整季后赛战况与荣誉榜：底部栏「综合赛制」按钮。",
                po_day(ctx, m1),
                po_line(ctx, m1, plan[14].2, true),
            )
        };
        for tid in all_real_kpl_team_ids(ctx) {
            ctx.news_push(tid, "KPL 季后赛战报", &content, "KPL");
        }
        ctx.save_set_string(&key, "1");
    }
}

pub(crate) fn maybe_playoffs(ctx: &mut StableServerCtx<'_>) {
    if !UNIFIED_PLAYOFFS {
        return;
    }
    let mut gt = if PERF_LOG { Some(std::time::Instant::now()) } else { None };
    let mut gb = String::new();
    let mut gl = |n: &str, t: &mut Option<std::time::Instant>| {
        if let Some(ref mut ts) = t {
            gb.push_str(&format!("{n}:{} ", ts.elapsed().as_millis()));
            *ts = std::time::Instant::now();
        }
    };
    // 赛季末 A/B 容器会被本函数强制 finalize，之后 sab_comps（只看未 finalize
    // 的容器）会返回 None——不能因此就整段跳过，否则名次编码和最终名次新闻
    // 永远推不出去。
    let c_opt = sab_comps(ctx).or_else(|| sab_comps_all(ctx));
    gl("sabc", &mut gt);
    let Some(c) = c_opt else {
        return;
    };
    let mids = (comp_mids(ctx, c.s), comp_mids(ctx, c.a));
    gl("mids", &mut gt);
    let (Some(s_mids), Some(a_mids)) = mids else {
        return;
    };
    if s_mids.len() < 45 || a_mids.len() < 45 {
        return;
    }
    let over = s_mids[..45].iter().all(|m| is_played(ctx, *m))
        && a_mids[..45].iter().all(|m| is_played(ctx, *m));
    gl("scan45", &mut gt);
    if !over {
        return;
    }
    let tag = s_mids[0];
    // 槽位 id 第一次读到就落盘：合并后 A 容器的 playoffs 会被清空，
    // 之后再读就是 0 个，必须靠这里保存的原始 8 个 id。
    let sids_key = format!("po_sids_{}", tag);
    let aids_key = format!("po_aids_{}", tag);
    let (s_po, a_po) = match (save_id_list(ctx, &sids_key), save_id_list(ctx, &aids_key)) {
        (Some(s), Some(a)) if s.len() >= 8 && a.len() >= 8 => (s, a),
        _ => {
            let (Some(s), Some(a)) =
                (comp_playoff_ids(ctx, c.s), comp_playoff_ids(ctx, c.a))
            else {
                return;
            };
            if s.len() < 8 || a.len() < 8 {
                return;
            }
            let join = |v: &[usize]| {
                v.iter()
                    .map(|x| x.to_string())
                    .collect::<Vec<_>>()
                    .join(",")
            };
            ctx.save_set_string(&sids_key, &join(&s));
            ctx.save_set_string(&aids_key, &join(&a));
            // 这一届从此可以被 `sab_all_s_comps` 认出来了 ⇒ 让它那份跨帧缓存
            // 失效。守卫只看 LeagueCompetition id 集合，而这两个键是**赛季中途**
            // 才写的，id 集合不会变 —— 不作废就会永远漏掉本届。
            lock_played().all_s_comps = None;
            (s, a)
        }
    };
    gl("po_ids", &mut gt);
    let sk = format!("po_s_{}", tag);
    let ak = format!("po_a_{}", tag);
    // ⚠️ 快照读出来必须校验：旧版本按「只看胜场」排过名次，已把 0-0 挂名队
    // 排进前 6（实测 S 组 #6-#9 全是挂名队）并把这份脏名次写进了存档。
    // 如果照旧复用，新的排序修法永远不会生效 —— 又是一次「修法自失效」。
    // 所以：快照里前 6 含挂名队就判定为脏，作废重建。
    //
    // 判定改用跨 tick 的 `filler_ids`（= 所有挂名队 Team id），不再逐队读名。
    // 实测 2026-11-28：旧写法 12 次 `team_name`（每次一次 FFI）占每帧 24~40ms，
    // 而 `filler_ids` 每帧本来就要用（`block_filler_transfers`），查一下就完事。
    let fillers: HashSet<usize> = filler_ids(ctx).into_iter().collect();
    let snapshot_ok = |ids: &[usize]| ids.len() >= 6 && !ids[..6].iter().any(|t| fillers.contains(t));
    let snapshot = match (save_id_list(ctx, &sk), save_id_list(ctx, &ak)) {
        (Some(s), Some(a)) if snapshot_ok(&s) && snapshot_ok(&a) => (s, a),
        _ => {
            let s: Vec<usize> = standings_ranked(ctx, c.s).iter().map(|r| r.team).collect();
            let a: Vec<usize> = standings_ranked(ctx, c.a).iter().map(|r| r.team).collect();
            if s.len() < 6 || a.len() < 6 {
                return;
            }
            let join = |v: &[usize]| {
                v.iter()
                    .map(|x| x.to_string())
                    .collect::<Vec<_>>()
                    .join(",")
            };
            ctx.save_set_string(&sk, &join(&s));
            ctx.save_set_string(&ak, &join(&a));
            // 同步保存 B 组第三轮名次快照（13-18 名），供 5 月挑战者杯全 18 队顺位兜底。
            let b: Vec<usize> = standings_ranked(ctx, c.b)
                .into_iter()
                .map(|r| r.team)
                .filter(|t| !fillers.contains(t))
                .collect();
            if !b.is_empty() {
                ctx.save_set_string(&format!("po_b_{}", tag), &join(&b));
            }
            (s, a)
        }
    };
    let (s_rank, a_rank) = snapshot;
    gl("snapshot", &mut gt);
    let Some(plan) = po_plan(&s_rank, &a_rank) else {
        return;
    };
    let mut pt = if PERF_LOG { Some(std::time::Instant::now()) } else { None };
    let mut pb = String::new();
    let mut pl = |n: &str, t: &mut Option<std::time::Instant>| {
        if let Some(ref mut ts) = t {
            pb.push_str(&format!("{n}:{} ", ts.elapsed().as_millis()));
            *ts = std::time::Instant::now();
        }
    };
    pl("pre", &mut pt);
    let mut po_mids: Vec<usize> = Vec::with_capacity(16);
    for k in 0..8 {
        po_mids.push(s_po[k]);
        po_mids.push(a_po[k]);
    }

    // 进入季后赛窗口：将 TACC 展示名切为 `league.kpl`（"KPL"），使原生冠军新闻、
    // 颁奖典礼、最佳阵容与历史纪录显示「KPL 春/夏季赛」而非「KPL S组」。
    set_playoff_display(ctx);

    let all_done = playoff_all_played(ctx, &po_mids);

    // 取消多余的 3-4 名排位赛（a_po[7] = po_mids[15]）：
    // 若未开打，将其停放至 2099，并在季后赛进行期间保持 A 容器 8 槽（含停放 2099 的 a_po[7]），
    // 防止引擎在 Day 6 看到前 7 场打完就提前 finalize A 组并颁发假 A 组冠军；
    // Day 7 总决赛完赛后（all_done）再立即清空 A/B 组 playoffs，保证全联盟唯一 KPL 总冠军。
    if po_mids.len() >= 16 && !is_played(ctx, po_mids[15]) {
        let d15 = match_date(ctx, po_mids[15]);
        if !d15.starts_with("2099") && !d15.is_empty() {
            park_unplayed_match(ctx, po_mids[15]);
        }
        if !all_done && !is_finalized(ctx, c.a) {
            set_comp_playoffs(ctx, c.a, &a_po[..8]);
        }
    }

    // B 组第二轮后全淘汰：v2.4.0 起 `TACJ` 已并入 `region 1`（`TACJ2` K甲独立守住 `region 5`），
    // 引擎永远不再读 `TACJ.playoffs`，因此 B 组永久保持 `[]`，彻底消灭假季后赛与假冠军。
    set_comp_playoffs(ctx, c.b, &[]);

    let built_key = format!("po_built_{}", tag);
    let first = ctx.save_get_string(&built_key).is_none();
    let news_key = format!("po_full_news_{}", tag);
    let first_news = ctx.save_get_string(&news_key).is_none();
    for i in 0..plan.len() {
        let mid = po_mids[i];
        let (x, y, _label) = plan[i];
        if is_played(ctx, mid) {
            continue;
        }
        let jx = po_ref_json(ctx, x, &po_mids);
        let jy = po_ref_json(ctx, y, &po_mids);
        for (field, want) in [("team1", &jx), ("team2", &jy)] {
            let cur = ctx
                .record_get_json(RecordKindV1::Match, mid, field)
                .unwrap_or_default();
            if cur.trim() != want.trim() {
                match_set_side_json(ctx, mid, field, want);
            }
        }
    }
    pl("setmatch", &mut pt);

    // Day 7 总决赛前原生发奖武装：
    // 前 14 场已全部完赛（3–10 名均已落定）、总决赛 `po_mids[14]` 尚未开打时：
    //   1. 按引擎模板重排 `S.playoffs`（`slot7` 保持总决赛不变，5/6 用败者组 R3 两场）；
    //   2. 备份 `S.standings` 到 `po_s_standings_bak_{tag}`，临时写入 10 队递减胜场，
    //      使引擎在总决赛结束瞬间原生给 1–10 名发奖并写入 `FinanceReport.incomes`；
    //   3. 标记 `native_prize_armed_{tag}="1"`，防 `pay_prizes` 重复加钱。
    if ENCODE_S_RANKING && !all_done && !is_played(ctx, po_mids[14]) {
        if let Some(top10) = pre_final_top10(ctx, &po_mids) {
            let seeded = comp_is_seeded_de(ctx, c.s);
            let want = encode_s_playoffs_order(&po_mids, seeded);
            set_comp_playoffs(ctx, c.s, &want);

            let bak_key = format!("po_s_standings_bak_{}", tag);
            let r3_key = format!("po_s_r3_standings_{}", tag);
            let armed_key = format!("native_prize_armed_{}", tag);
            if ctx.save_get_string(&bak_key).is_none() {
                if let Some(raw_st) =
                    ctx.record_get_json(RecordKindV1::LeagueCompetition, c.s, "standings")
                {
                    ctx.save_set_string(&bak_key, &raw_st);
                    if ctx.save_get_string(&r3_key).is_none() {
                        ctx.save_set_string(&r3_key, &raw_st);
                    }
                }
            }
            if ctx.save_get_string(&bak_key).is_some() {
                let tmp_st = build_temp_s_standings_json(&top10);
                let cur_st = ctx
                    .record_get_json(RecordKindV1::LeagueCompetition, c.s, "standings")
                    .unwrap_or_default();
                if cur_st.trim() != tmp_st {
                    rec_set_json(ctx, RecordKindV1::LeagueCompetition, c.s, "standings", &tmp_st);
                }
                if ctx.save_get_string(&armed_key).is_none() {
                    ctx.save_set_string(&armed_key, "1");
                }
            }
        }
    }

    // 完整 15 场赛程落盘（客户端「季后赛」面板的数据源）+ 每日战报新闻。
    publish_po_board(ctx, &po_mids, &plan);
    pl("board", &mut pt);
    push_po_day_news(ctx, tag, &po_mids, &plan);
    pl("daynews", &mut pt);
    if PERF_LOG {
        let n = PO_TICKS2.fetch_add(1, Ordering::Relaxed);
        if n < 10 || n % 60 == 0 {
            po_log_file(&format!("[po#{n}] entry[{}] {}", gb.trim(), pb.trim()));
        }
    }

    // 15 场全部结束后：
    //   1. 将 S 组真实第三轮战绩永久留存在 `po_s_r3_standings_{tag}` 供面板展示；
    //   2. 按统一季后赛真实 1–10 名重写 `S.standings`（v2 无撞重格式：前 6 名胜场严格高于 7–10 名），
    //      既确保 A 组队夺冠也能 100% 拿奖杯并触发赞助奖金，又彻底消除引擎 `comp_ranking(TACC)`
    //      在 rank 7..10 撞重硬中断只返回 6–9 队（导致 5/4 东部挑战者杯 15 队错乱）的根因；
    //      旧版已落盘 `"1"` 的存档读档时也会自动自愈升级到 `"2"`；
    //   3. 清空 A/B 组 playoffs 再 finalize、编码 S、推新闻与结算公告。
    if all_done {
        let bak_key = format!("po_s_standings_bak_{}", tag);
        let r3_key = format!("po_s_r3_standings_{}", tag);
        let restored_key = format!("po_s_standings_restored_{}", tag);
        if ctx.save_get_string(&restored_key).as_deref() != Some(S_STANDINGS_POST_PO_VER) {
            let bak_opt = ctx.save_get_string(&bak_key);
            let cur_opt = ctx.record_get_json(RecordKindV1::LeagueCompetition, c.s, "standings");
            if ctx.save_get_string(&r3_key).is_none() {
                if let Some(src) = bak_opt.as_deref().or(cur_opt.as_deref()) {
                    ctx.save_set_string(&r3_key, src);
                }
            }
            let stat_src = bak_opt
                .as_deref()
                .or(cur_opt.as_deref())
                .unwrap_or("{}");
            if let Some(ranking) = final_ranking(ctx, &po_mids) {
                if let Some(clean_st) = build_post_playoff_s_standings_json(stat_src, &ranking) {
                    if cur_opt.as_deref().map(str::trim) != Some(clean_st.as_str()) {
                        rec_set_json(ctx, RecordKindV1::LeagueCompetition, c.s, "standings", &clean_st);
                    }
                    ctx.save_set_string(&restored_key, S_STANDINGS_POST_PO_VER);
                    if bak_opt.is_some() {
                        ctx.save_remove_key(&bak_key);
                    }
                }
            } else if let Some(bak) = bak_opt {
                // 极端旧档 `final_ranking` 暂不可用时的降级兜底（不标 v2，待可用后自动升级）。
                let merged =
                    restore_s_standings_with_a_playoff_teams(&bak, &a_rank[..4], &fillers);
                rec_set_json(ctx, RecordKindV1::LeagueCompetition, c.s, "standings", &merged);
                ctx.save_set_string(&restored_key, "1");
                ctx.save_remove_key(&bak_key);
            }
        }
        set_comp_playoffs(ctx, c.a, &[]);
        set_comp_playoffs(ctx, c.b, &[]);
        for cid in [c.a, c.b] {
            let fin = ctx
                .record_get_json(RecordKindV1::LeagueCompetition, cid, "finalized")
                .unwrap_or_default();
            if fin.trim() != "true" {
                rec_set_json(ctx, RecordKindV1::LeagueCompetition, cid, "finalized", "true");
            }
        }
        if ENCODE_S_RANKING {
            let seeded = comp_is_seeded_de(ctx, c.s);
            let want = encode_s_playoffs_order(&po_mids, seeded);
            set_comp_playoffs(ctx, c.s, &want);
        }
        if PUSH_RANK_NEWS {
            let news_key = format!("rank_news_{}", tag);
            if ctx.save_get_string(&news_key).is_none() {
                if let Some(ranking) = final_ranking(ctx, &po_mids) {
                    let lines = ranking
                        .iter()
                        .enumerate()
                        .map(|(i, &t)| format!("{}. {}\n", i + 1, team_name(ctx, t)))
                        .collect::<String>();
                    let content = format!(
                        "KPL 统一季后赛最终名次：\n{}1–4 名由双败季后赛决定，5–10 名由排位赛决定。\n以上为 KPL 官方最终名次。",
                        lines
                    );
                    let recipients = all_real_kpl_team_ids(ctx);
                    for &tid in &recipients {
                        ctx.news_push(tid, "KPL 最终名次", &content, "KPL");
                    }
                    ctx.save_set_string(&news_key, "1");
                }
            }
        }
        if PAY_PRIZES {
            pay_prizes(ctx, &po_mids, tag);
        }
    }

    if first {
        ctx.save_set_string(&built_key, "1");
    }
    if first_news && !all_done {
        ctx.save_set_string(&news_key, "1");
        let mut bracket = String::new();
        for slot in 0..plan.len() {
            bracket.push_str(&po_line(ctx, po_mids[slot], PO_ROUND_CN[slot], false));
            bracket.push('\n');
        }
        let content = format!(
            "KPL 统一季后赛完整赛程（15 场，全部 BO7，S/A 合流，A5/A6 淘汰）：\n\
             胜者组：S1 {}、S2 {}、S3 {}、S4 {}\n\
             败者组：S5 {}、S6 {}、A1 {}、A2 {}、A3 {}、A4 {}\n\
             \n{}",
            team_name(ctx, s_rank[0]),
            team_name(ctx, s_rank[1]),
            team_name(ctx, s_rank[2]),
            team_name(ctx, s_rank[3]),
            team_name(ctx, s_rank[4]),
            team_name(ctx, s_rank[5]),
            team_name(ctx, a_rank[0]),
            team_name(ctx, a_rank[1]),
            team_name(ctx, a_rank[2]),
            team_name(ctx, a_rank[3]),
            bracket
        );
        for tid in all_real_kpl_team_ids(ctx) {
            ctx.news_push(tid, "KPL 统一季后赛完整赛程", &content, "KPL");
        }
    }
    if PERF_LOG {
        let n = PO_TICKS.fetch_add(1, Ordering::Relaxed);
        if n < 10 || n % 60 == 0 {
            po_log_file(&format!(
                "[po#{n}] entry[{}] mid[{}] tail:{}",
                gb.trim(),
                pb.trim(),
                pt.map_or(0, |ts| ts.elapsed().as_millis())
            ));
        }
    }
}

