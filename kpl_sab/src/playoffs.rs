use crate::*;

// ============================ 统一季后赛（S+A 12 队，B 组淘汰） ============================
// 第三轮（45 场）全部打完后，按第三轮的 S/A 名次排季后赛：
//   S1-S4 → 胜者组；S5/S6 → 败者组第二轮；A1-A4 → 败者组第一轮；A5/A6 淘汰。
// 胜者组第一轮败者 → 败者组第三轮；胜者组决赛败者 → 败者组决赛；胜者组冠军进总决赛。
// 引擎给每个 LeagueCompetition 固定 8 个季后赛 Match 槽（日期 = 4/16..5/3 共 8 天），
// 本 mod 接管 S/A 两个容器的 16 个槽（槽 k 固定是第 k 个季后赛日，一天一个容器一场）：
//   S 槽 0..7 = 胜者组R1a / 胜者组R1b / 败者组R2a / 胜者组R2 / 败者组R3a /
//               败者组R4 / 败者组决赛 / 总决赛
//   A 槽 0..7 = 败者组R1a / 败者组R1b / 败者组R2b / 9-10名 / 败者组R3b /
//               7-8名 / 5-6名 / 3-4名
// 依赖链保证上一轮总是早一天。A5/A6 不进季后赛（只排 11-12 名次，没有比赛）。
// 队伍引用：已知的真队写死 {"Normal":id}；上一轮没打完时写引擎自己的
// {"WinnerOf":mid} / {"LoserOf":mid}，每天 tick 都会重新算一遍（打完就换成真队）。
pub(crate) const UNIFIED_PLAYOFFS: bool = true;
/// 统一季后赛 16 场全部打完后，把 S 容器(comp 1)的 `playoffs` 数组重排成
/// 引擎 6 队双败模板能正确读出 1-6 名的顺序（只改数组顺序，不改任何比分）。
/// 目标槽序：[任意, 任意, #189(负者狼队), #188(负者EDG.M), 任意,
///            #193(负者JDG), #194(负者TTG), #195(RW胜/AG负)]
/// 引擎按 1=slot7胜者、2=slot7负者、3=slot6负者、4=slot5负者、
/// 5/6=slot2/slot3负者(按积分排序) 计算，因此 5/6 会变成狼队/EDG.M。
pub(crate) const ENCODE_S_RANKING: bool = true;
/// A组(TACC2, league 7) 和 B组(TACJ, league 5) 不再单独发奖。
/// 统一名次只在 S组(league 1) 的 prize_money 发一次，避免同一支队
/// 在两张表里各拿一份（实测 TTG 3+5、JDG 1.5+2.5、RW 10+0.8）。
/// B组 playoffs 被清空、1-6 名取不到，本来也发不出。
pub(crate) const ZERO_AB_PRIZES: bool = true;
/// 季后赛 16 场全部打完后，按真实比赛结果（含 7-8、9-10 名排位赛）推一条
/// 「KPL 最终名次」新闻。引擎自带的冠军新闻 7-10 名读的是积分榜，会列出
/// 挂名队；这条新闻给出权威的完整 1-10 名（1-6 双败、7-10 排位赛）。
pub(crate) const PUSH_RANK_NEWS: bool = true;

/// 奖金由 mod 自己发（`Team.total_balance`），不再依赖引擎的 `League.prize_money`。
///
/// 原因（2026-11-22 实测，当时 0.6.5 引擎）：引擎的 `prize_money` 是**定长 5 档**，只认 1–5 名；
/// 0.8.0 引擎一级联赛已扩成 10 档（次级仍 5 档），但 A/B 组仍被 `zero_ab_prizes` 清零；
/// 我们的统一季后赛是 1–10 名（1–6 双败 + 7–10 排位赛），6 名以后结构上发不出钱。
/// 而 A/B 两张表又被 `ZERO_AB_PRIZES` 清零，实测存档里 TACJ 和 TACC2 都是
/// `[0,0,0,0,0]` —— 除 S 组前 5 名外全联盟一分钱没有。
///
/// 数额口径（用户 2026-11-22 定）：按游戏 S 组的 5 档数值
/// `10 / 5 / 3 / 1.5 / 0.8`（单位：亿），摊到 10 个名次上：
///   第 1 名 → 10；第 2 名 → 5；第 3/4/5 名 → 3；第 6/7/8 名 → 1.5；第 9/10 名 → 0.8。
/// 11/12 名（A5/A6，第二轮后淘汰、不进季后赛）不发。幂等键 `prize_paid_{tag}`。
pub(crate) const PAY_PRIZES: bool = true;
/// 每个名次对应的奖金（亿），索引 = 名次 - 1；第 11/12 名不在表里 = 0。
pub(crate) const PRIZE_BY_RANK: [f64; 10] = [10.0, 5.0, 3.0, 3.0, 3.0, 1.5, 1.5, 1.5, 0.8, 0.8];
/// 发奖失败最多重试几次（每个管理 tick 一次）。全部到账或放弃后才推新闻。
pub(crate) const PRIZE_MAX_TRIES: usize = 8;

#[derive(Clone, Copy)]
pub(crate) enum PoSrc {
    Team(usize),
    Win(usize),
    Lose(usize),
}

/// 16 场季后赛蓝图（索引 = 槽位顺序：S0,A0,S1,A1,...），Win/Lose 指向蓝图索引。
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
        (PoSrc::Lose(12), PoSrc::Lose(10), "3-4名"),
    ])
}

pub(crate) fn comp_playoff_ids(ctx: &StableServerCtx<'_>, cid: usize) -> Option<Vec<usize>> {
    ctx.record_get_json(RecordKindV1::LeagueCompetition, cid, "playoffs")
        .map(|j| parse_ids(&j))
}

/// 按 16 场季后赛的真实结果算出 1-10 名（A5/A6 不在表里 = 淘汰、无排名）。
///
/// 引用顺序见 `po_plan`：`po_mids[14]` 总决赛、`[15]` 3-4 名、`[13]` 5-6 名、
/// `[11]` 7-8 名、`[7]` 9-10 名。每一场：胜者拿奇数名次、负者拿下一个。
/// 任何一场没打完就返回 None（名次还没定，不能发奖）。
pub(crate) fn final_ranking(ctx: &StableServerCtx<'_>, po_mids: &[usize]) -> Option<Vec<usize>> {
    let pairs = [
        po_mids[14], po_mids[15], po_mids[13], po_mids[11], po_mids[7],
    ];
    let mut out = Vec::with_capacity(10);
    for mid in pairs {
        let (w, _, _) = match_result(ctx, mid)?;
        let l = po_loser_of(ctx, mid)?;
        out.push(w);
        out.push(l);
    }
    // 重复 = 引用没解析成真队（同一支队出现在两个名次），不能发奖。
    // ⚠️ 不能额外要求 `t > 0`：T1 的 team id 就是 0（实测 dump `#1 T1 (0)`）。
    // 这条曾经让任何含 id 0 队的名次整份作废。
    let mut seen = HashSet::new();
    if !out.iter().all(|t| seen.insert(*t)) {
        return None;
    }
    Some(out)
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
    // 找本届 tag：和 `maybe_qualification` 同一套（S 容器首场 id）。
    let tag = sab_comps(ctx)
        .or_else(|| sab_comps_all(ctx))
        .and_then(|c| comp_mids(ctx, c.s))
        .and_then(|v| v.first().copied());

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

/// 把 S/A/B 三组当前积分落盘给客户端。
///
/// 格式（制表符分隔，首行是版本标记）：
///   v1
///   <组>\t<组内名次>\t<队伍 id>\t<胜>\t<负>\t<小局胜>\t<小局负>\n…
///   组 = S / A / B
///
/// 名次用 `standings_ranked`（真队优先 → 胜场 → set 差），和决定季后赛席位的
/// `po_plan` 是同一个口径 —— 否则面板上第 6 名和真正进季后赛的第 6 名可能不同，
/// 玩家会以为面板错了。挂名队（0-0 的 DSM/YTG…）不打季后赛，这里也不列。
///
/// 赛季还没开打/已换季后 `sab_comps` 可能为 None：那就发一份空表（只留 `v1`），
/// 客户端会显示「尚未开赛」，而不是留着上一届的旧数据。
pub(crate) fn publish_sab_board(ctx: &mut StableServerCtx<'_>) {
    let mut out = String::from("v1\n");
    if let Some(c) = sab_comps(ctx).or_else(|| sab_comps_all(ctx)) {
        for (tag, cid) in [("S", c.s), ("A", c.a), ("B", c.b)] {
            let mut rank = 0;
            for r in standings_ranked(ctx, cid) {
                if seat_of(ctx, r.team) == Seat::Filler12 {
                    continue; // 挂名队不进榜（和 po_plan 取前 6 的口径一致）
                }
                rank += 1;
                out.push_str(&format!(
                    "{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                    tag, rank, r.team, r.win, r.lose, r.set_win, r.set_lose
                ));
            }
        }
    }
    if ctx.save_get_string(SAB_BOARD_KEY).as_deref() != Some(out.as_str()) {
        ctx.save_set_string(SAB_BOARD_KEY, &out);
    }
}

/// 找 "Masters" 这个 Tournament 下已 finalize 的 TournamentCompetition。
pub(crate) fn find_masters_comp(ctx: &StableServerCtx<'_>) -> Option<usize> {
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
            if fin {
                best = Some(best.map_or(cid, |b: usize| b.max(cid)));
            }
        }
        if let Some(b) = best {
            return Some(b);
        }
    }
    None
}

/// 按名次发奖：改 `Team.total_balance`（单位与 games 内一致），并推一条明细新闻。
/// 幂等：赛季标记 `prize_paid_{tag}` 写过就跳过。
///
/// 读数用 `team_get_json("total_balance")` 再按数字原样加（不假设是整数还是浮点，
/// 也不假设单位 —— 只做「当前值 + 奖金」）。
pub(crate) fn pay_prizes(ctx: &mut StableServerCtx<'_>, po_mids: &[usize], tag: usize) {
    let key = format!("prize_paid_{}", tag);
    if ctx.save_get_string(&key).is_some() {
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
    let Some(ranking) = final_ranking(ctx, po_mids) else {
        return;
    };
    // ⚠️ 重试不能重复发：第 1 次可能 8 队成功 2 队失败，第 2 次重来会把那 8 队
    // 再发一遍。所以已到账的队 id 逐个记进 `prize_done_{tag}`，重试时跳过。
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
        // ⚠️ 写完必须回读校验：`total_balance` 能不能写是推断的（exe 字段表里有
        // 这个名字，但没实测过写路径）。`team_set_json` 返回 true 只代表调用成功，
        // 不代表字段真的变了。不回读就可能「新闻说发了、钱没到」。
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
            // 新闻里带上回读到的实际余额，玩家/我都能直接核对钱有没有进账。
            // 余额是内部单位，也换成人民币万元再显示（与游戏界面同口径）。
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
            let raw = before.map(|b| b.trim().to_string()).unwrap_or_else(|| "读取失败".into());
            lines.push_str(&format!(
                "{}. {}：应发 {} 万元，未到账（资金字段原值={}）\n",
                i + 1,
                team_name(ctx, t),
                yi_to_wan(amount),
                raw
            ));
        }
    }
    // 只有全部到账才收工；有失败就留着重试。最后一次尝试仍然失败时也推新闻，
    // 否则玩家永远不知道钱没发。
    let give_up = failed > 0 && tries + 1 >= PRIZE_MAX_TRIES;
    if failed == 0 || give_up {
        let mut content = format!(
            "KPL 赛季奖金已发放（按最终名次）：\n{}\n\
             数额口径（人民币）：1 名 {} 万元、2 名 {} 万元、3-5 名 {} 万元、\
             6-8 名 {} 万元、9-10 名 {} 万元；\
             11-12 名（A5/A6）第二轮后淘汰，不发奖金。",
            lines,
            yi_to_wan(PRIZE_BY_RANK[0]),
            yi_to_wan(PRIZE_BY_RANK[1]),
            yi_to_wan(PRIZE_BY_RANK[2]),
            yi_to_wan(PRIZE_BY_RANK[5]),
            yi_to_wan(PRIZE_BY_RANK[8])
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

/// 「当前值 + 奖金」。保留原始字面量格式：整数就写整数，带小数点就写浮点。
/// ⚠️ 单位换算：奖金表按游戏 UI 的「亿」（1 亿 = 1e8 韩元）计。`data_setting` 里
/// 球队 `money` 也是这个量纲（北京JDG money=116 = 116 亿），而 `prize_money`
/// 就是 `[10,5,3,1.5,0.8]` 亿。但 `total_balance` 的存储量纲**没实测过** —— 可能是
/// 亿，也可能是原始韩元。所以按数值大小判：>= 1e6 视为原始单位（×1e8），
/// 否则视为亿（×1）。判错的最坏后果只是奖金多/少 1e8 倍，而回读校验会把它
/// 当成没到账 → 不写 paid 键 → 也绝不重复发。
pub(crate) fn add_amount(cur: &str, amount: f64) -> Option<String> {
    let t = cur.trim();
    let v: f64 = t.parse().ok()?;
    let scale = if v.abs() >= 1e6 { 1e8 } else { 1.0 };
    let sum = v + amount * scale;
    Some(if t.contains('.') || (amount * scale).fract() != 0.0 {
        format!("{}", sum)
    } else {
        format!("{}", sum as i64)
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

/// 把 CN 三个联赛(1=S / 5=B / 7=A)的引擎奖金表清零 —— 奖金改由 `pay_prizes`
/// 直接发到球队资金，按官方 1-10 名（0.8.0 引擎已有 10 档，但 A/B 会被并进
/// 同一张名次表、sab 名次和引擎名次也不一致）。
/// 不清零就会重复发：引擎按它自己的名次发一次，mod 再按官方名次发一次。
/// 幂等：已经是 0 就不重复写。
pub(crate) fn zero_ab_prizes(ctx: &mut StableServerCtx<'_>) {
    if !ZERO_AB_PRIZES {
        return;
    }
    // TACC(S) / TACJ(B) / TACC2(A) 三张表都清零。TACJ2(K甲) 保留引擎奖金。
    // 用联赛名查 id，不硬编码 —— data_setting 改顺序后硬编码会静默清错联赛。
    let lids: Vec<usize> = ["TACC", "TACJ", "TACC2"]
        .iter()
        .filter_map(|n| league_id_by_name(ctx, n))
        .collect();
    for lid in lids {
        let cur = ctx
            .record_get_json(RecordKindV1::League, lid, "prize_money")
            .unwrap_or_default();
        if let Some(zero) = zero_prize_json(&cur) {
            rec_set_json(ctx, RecordKindV1::League, lid, "prize_money", &zero);
        }
    }
}

/// 完整 16 场季后赛赛程的落盘键（mod 存档命名空间，客户端面板读它）。
/// 每行一场，'\t' 分隔：`日期 \t 轮次名 \t team1 \t 比分1 \t 比分2 \t team2`。
/// 顺序 = 8 个季后赛日 × 2 场（S 容器槽 k + A 容器槽 k），和比赛日期一一对应。
/// 未确定的一方写 0，未打完的比分写 -1（都是客户端能识别的哨兵）。
pub(crate) const PO_BOARD_KEY: &str = "kpl_po_board";

/// 16 个槽位在面板/新闻里显示的轮次名（和 po_plan 的槽序一一对应）。
pub(crate) const PO_ROUND_CN: [&str; 16] = [
    "胜者组 R1", "败者组 R1", "胜者组 R1", "败者组 R1",
    "败者组 R2", "败者组 R2", "胜者组 R2", "9-10 名",
    "败者组 R3", "败者组 R3", "败者组 R4", "7-8 名",
    "败者组决赛", "5-6 名", "总决赛", "3-4 名",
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

/// 把完整 16 场赛程写进存档（客户端面板的数据源）。幂等：内容没变就不写。
pub(crate) fn publish_po_board(
    ctx: &mut StableServerCtx<'_>,
    po_mids: &[usize],
    plan: &[(PoSrc, PoSrc, &'static str)],
) {
    let mut out = String::from("v1\n");
    for slot in 0..16 {
        let mid = po_mids[slot];
        // 顺序：日期 \t 轮次 \t team1 \t team2 \t 比分1 \t 比分2
        // 未定用空串，不能用 "0" 当哨兵：T1 的 team id 就是 0（实测 dump
        // `#1 T1 (0)`），拿 0 当「待定」会把真队名吞掉。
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
            plan[slot].2,
            t("team1"),
            t("team2"),
            s1,
            s2
        ));
    }
    if ctx.save_get_string(PO_BOARD_KEY).as_deref() != Some(out.as_str()) {
        ctx.save_set_string(PO_BOARD_KEY, &out);
    }
}

/// 每个季后赛日 2 场都打完后推一条战报（8 天最多 8 条）。
/// 只在装好本版之后新打完的日子推送；旧存档里已经打完的历史日不补发。
pub(crate) fn push_po_day_news(
    ctx: &mut StableServerCtx<'_>,
    tag: usize,
    po_mids: &[usize],
    plan: &[(PoSrc, PoSrc, &'static str)],
) {
    // 第一次跑（基线程/老存档）时，把已经打完的日子直接标记成「已报」但**不推送**，
    // 否则一次读档会补发 8 条历史战报。
    let init_key = format!("po_day_init_{}", tag);
    let baseline = ctx.save_get_string(&init_key).is_none();
    if baseline {
        for k in 0..8 {
            if is_played(ctx, po_mids[2 * k]) && is_played(ctx, po_mids[2 * k + 1]) {
                ctx.save_set_string(&format!("po_day_{}_{}", tag, k), "old");
            }
        }
        ctx.save_set_string(&init_key, "1");
    }
    for k in 0..8 {
        let (m1, m2) = (po_mids[2 * k], po_mids[2 * k + 1]);
        if !is_played(ctx, m1) || !is_played(ctx, m2) {
            break; // 日期是顺序推进的，本日没打完，后面的更没打完
        }
        let key = format!("po_day_{}_{}", tag, k);
        if ctx.save_get_string(&key).is_some() {
            continue;
        }
        let content = format!(
            "KPL 季后赛战报（{}）：\n{}\n{}\n完整 16 场对阵与实时比分：底部栏「季后赛」按钮。",
            po_day(ctx, m1),
            po_line(ctx, m1, plan[2 * k].2, true),
            po_line(ctx, m2, plan[2 * k + 1].2, true),
        );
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
    let mut gt = std::time::Instant::now();
    let mut gb = String::new();
    let mut gl = |n: &str, t: &mut std::time::Instant| {
        if PERF_LOG {
            gb.push_str(&format!("{n}:{} ", t.elapsed().as_millis()));
            *t = std::time::Instant::now();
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
            (s, a)
        }
    };
    let (s_rank, a_rank) = snapshot;
    gl("snapshot", &mut gt);
    let Some(plan) = po_plan(&s_rank, &a_rank) else {
        return;
    };
    let mut pt = std::time::Instant::now();
    let mut pb = String::new();
    let mut pl = |n: &str, t: &mut std::time::Instant| {
        if PERF_LOG {
            pb.push_str(&format!("{n}:{} ", t.elapsed().as_millis()));
            *t = std::time::Instant::now();
        }
    };
    pl("pre", &mut pt);
    let mut po_mids: Vec<usize> = Vec::with_capacity(16);
    for k in 0..8 {
        po_mids.push(s_po[k]);
        po_mids.push(a_po[k]);
    }

    // 注意：引擎每个比赛容器每天只打「playoffs[round]」一场（YearSchedule 的
    // LeaguePlayoff round 0..7），把一个容器塞 16 场只有前 8 场会被排进赛程。
    // 所以 S/A 两个容器各保持原生 8 个槽（一共 16 场）——这是 12:06 版实测跑通
    // 的结构。只在文本层把两个容器的季后赛都显示成「KPL 季后赛」。
    // B 组第二轮后全淘汰：它的 8 个季后赛槽清空，不再打自己的季后赛。
    //
    // ⚠️ 但**淘汰赛全部打完之后必须把它补回 8 个已 End 的槽**（见下面
    // `maybe_fill_b_playoffs` 的调用）：引擎 finalize 时按 playoffs 算 1-6 名，
    // 空数组一个名次都算不出来 ⇒ CN/TACJ 在国际杯东区申请的 4 个名额里有 2 个
    // 被静默跳过 ⇒ 池子 14 队 ⇒ 抽签兜底越界 panic。这里只在「季后赛还没打完」
    // 的阶段清空，打完就交给补槽逻辑。
    if !po_mids.iter().all(|m| is_played(ctx, *m)) {
        set_comp_playoffs(ctx, c.b, &[]);
    }

    let built_key = format!("po_built_{}", tag);
    let first = ctx.save_get_string(&built_key).is_none();
    // 完整赛程新闻单独一个键：升级到本版后当前赛季也会补推一次。
    let news_key = format!("po_full_news_{}", tag);
    let first_news = ctx.save_get_string(&news_key).is_none();
    for i in 0..16 {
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
    // 完整 16 场赛程落盘（客户端「季后赛」面板的数据源）+ 每日战报新闻。
    // 放在对阵改写之后：上一轮刚打完时，下一轮的 WinnerOf/LoserOf 已经解析成真队。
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

    // 16 场全部结束后 A/B 容器已经没有季后赛了，强制 finalize，
    // 否则赛季可能卡在「联赛未结束」不往下走。
    if po_mids.iter().all(|m| is_played(ctx, *m)) {
        // ⚠️ B 组的季后赛槽必须先补满再 finalize：引擎 finalize 时按 playoffs
        // 算 1-6 名，空数组就一个名次都算不出来，CN/TACJ 赛区在国际杯种子分配里
        // 会少供 2 队（东区申请 4 个），抽签池变成 14 队 → 兜底分配越界 panic。
        // `maybe_fill_b_playoffs` 依赖 `sab_comps`（只看**未 finalize** 的容器），
        // 一旦这里先把 B 标成 finalized，它就再也补不上了 —— 所以必须在
        // 打上 finalized 之前补。（0.6.5 上这个顺序问题比种子表偏移更致命：
        // 它完全不依赖内存扫描。）
        maybe_fill_b_playoffs(ctx);
        for cid in [c.a, c.b] {
            let fin = ctx
                .record_get_json(RecordKindV1::LeagueCompetition, cid, "finalized")
                .unwrap_or_default();
            if fin.trim() != "true" {
                rec_set_json(ctx, RecordKindV1::LeagueCompetition, cid, "finalized", "true");
            }
        }
        // 名次编码：引擎每个容器按 6 队双败模板算名次，我们的槽序从 5 名
        // 开始对不上。16 场都 End 后把 S 容器的 8 个槽重排成引擎模板
        // 的语义顺序（全部是已打完的真实比赛，比分不动）：
        //   slot0/1/4 = #190/#191/#192（不影响名次）
        //   slot2 = #189（负者狼队，rank5）
        //   slot3 = #188（负者EDG.M，rank6）
        //   slot5 = #193（负者JDG，rank4）
        //   slot6 = #194（负者TTG，rank3）
        //   slot7 = #195（RW胜AG，rank1/2）
        // 引擎实际读法：1=slot7胜者、2=slot7负者、3=slot6负者、
        // 4=slot5负者、5/6=slot2/slot3负者按积分排序。
        if ENCODE_S_RANKING {
            let want = [
                po_mids[4], po_mids[6], po_mids[2], po_mids[0],
                po_mids[8], po_mids[10], po_mids[12], po_mids[14],
            ];
            set_comp_playoffs(ctx, c.s, &want);
        }
        // 最终名次新闻：全部 16 场已 End，按真实结果取 1-10 名。
        // 顺序 = 总决赛(1/2)、3-4名赛、5-6名赛、7-8名赛、9-10名赛。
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
                        "KPL 统一季后赛最终名次：\n{}1-6 名由双败季后赛决定，7-10 名由排位赛决定。\n以上为 KPL 官方最终名次。",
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
        // 奖金：引擎的 `prize_money` 只有 5 档，发不到 6-10 名；这里按官方名次
        // 直接给球队资金，并推一条明细新闻（否则玩家完全不知道发了没有）。
        if PAY_PRIZES {
            pay_prizes(ctx, &po_mids, tag);
        }
    }

    if first {
        ctx.save_set_string(&built_key, "1");
    }
    if first_news && !(po_mids.iter().all(|m| is_played(ctx, *m))) {
        ctx.save_set_string(&news_key, "1");
        // 完整 16 场对阵（全部轮次 + 日期），不是摘要。第一轮对阵已知，
        // 后续轮次写「胜者/负者」，打完由每日战报补齐。
        let mut bracket = String::new();
        for slot in 0..16 {
            bracket.push_str(&po_line(ctx, po_mids[slot], PO_ROUND_CN[slot], false));
            bracket.push('\n');
        }
        let content = format!(
            "KPL 统一季后赛完整赛程（16 场，全部 BO7，S/A 合流，A5/A6 淘汰）：\n\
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
                pt.elapsed().as_millis()
            ));
        }
    }
}

