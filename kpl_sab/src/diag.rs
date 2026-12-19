use crate::*;

/// 把「当前到底选中了哪三个容器、为什么」写进 mod 存档键 `kpl_diag_season`。
/// 静默失效是这套 mod 的顽疾：抽签/摘挂名/轮次/重分组全靠这几个 id，
/// 一旦选错就整季不生效且不留痕迹。每次 on_server_start 落一条，
/// 读档后直接看这个键就知道模组认的是哪一届赛季。
pub(crate) fn diag_season(ctx: &mut StableServerCtx<'_>) {
    let mut out = String::new();
    // 第一行先写数据包自检：认不出 18 真队时，下面所有数字都是 0/None，
    // 先看一眼这行就能区分「赛制没跑」和「数据包没装」。
    out.push_str(&format!(
        "kpl_real 真队数={}（>=18 = 数据包在位）\n",
        real_pack_team_count(ctx)
    ));
    let by_name = cn_d1_competitions(ctx);
    out.push_str(&format!("cn_d1_competitions={:?}\n", by_name));
    match sab_comps(ctx) {
        None => out.push_str("sab_comps=None\n"),
        Some(c) => {
            for (label, cid) in [("S", c.s), ("A", c.a), ("B", c.b)] {
                let mids = comp_mids(ctx, cid).unwrap_or_default();
                let played = mids.iter().take(45).filter(|m| is_played(ctx, **m)).count();
                let rows = ctx
                    .record_get_json(RecordKindV1::LeagueCompetition, cid, "standings")
                    .map(|j| parse_standings(&j).len())
                    .unwrap_or(0);
                let real = real_teams_in(ctx, cid).len();
                out.push_str(&format!(
                    "{label}: cid={cid} 首场={:?} 场数={} 已打={} 行数={} 真队={} finalized={}\n",
                    mids.first(),
                    mids.len(),
                    played,
                    rows,
                    real,
                    is_finalized(ctx, cid)
                ));
            }
        }
    }
    out.push_str(&format!("赛季结束(45场全End)={}\n", {
        match sab_comps(ctx) {
            Some(c) => [c.s, c.a, c.b]
                .iter()
                .map(|&cid| comp_mids(ctx, cid).map_or(false, |v| season_over(ctx, &v)))
                .map(|b| if b { "1" } else { "0" })
                .collect::<Vec<_>>()
                .join(""),
            None => "-".into(),
        }
    }));
    // 全部「完整赛程」的容器：反查失效时靠这段确认夏季容器到底存不存在、
    // 归属哪个联赛、有没有挂名队残留。`league_type` 直接读容器的字段。
    out.push_str("全部完整容器(≥45场)：\n");
    let mut all: Vec<usize> = ctx.record_ids(RecordKindV1::LeagueCompetition);
    all.sort_unstable();
    for cid in all {
        let Some(mids) = comp_mids(ctx, cid) else { continue };
        if mids.len() < 45 {
            continue;
        }
        let played = mids.iter().take(45).filter(|m| is_played(ctx, **m)).count();
        let ty = ctx
            .record_get_string(RecordKindV1::LeagueCompetition, cid, "league_type")
            .unwrap_or_else(|| "?".into());
        out.push_str(&format!(
            "cid={cid} type={ty} 首场={:?} 场数={} 已打={} 行数={} 真队={} finalized={}\n",
            mids.first(),
            mids.len(),
            played,
            ctx.record_get_json(RecordKindV1::LeagueCompetition, cid, "standings")
                .map(|j| parse_standings(&j).len())
                .unwrap_or(0),
            real_teams_in(ctx, cid).len(),
            is_finalized(ctx, cid)
        ));
    }
    // 资金字段探针：`total_balance` 到底能不能读、量纲是「亿」还是原始韩元，
    // 只有实测才知道。这里把**全部真队**的原始值写进诊断键 —— 若全是 None，
    // 说明发奖那条路根本走不通（而不是「发了没到账」）。
    //
    out.push_str("资金字段探针 total_balance：\n");
    for &t in all_real_kpl_team_ids(ctx).iter() {
        out.push_str(&format!(
            "  {}: {:?}\n",
            team_name(ctx, t),
            ctx.team_get_json(t, "total_balance")
        ));
    }
    ctx.save_set_string("kpl_diag_season", &out);
}

// ======================== 杯赛诊断（纯只读，不碰任何比赛逻辑） ========================
//
// 背景（2026-11-23 的教训）：想按「大师赛/挑战者杯名次」做年总积分，就必须拿到
// 杯赛的真实结果。可**按 record 字段名去字面搜存档是无效方法** ——
// `team_seeds` / `group_matches` / `tournament_matches` / `matches` / `standings`
// / `team1` 这些字符串在 139MB 解压存档里出现 **0 次**，而杯赛明明存在
// （玩家截图里大师赛对阵清清楚楚）。那条路会得出「数据不存在」的错误结论。
//
// 唯一可靠的读法是走引擎自己的记录接口：`record_get_json(TournamentCompetition, …)`。
// `maybe_swap_cup_fillers` 已经这么读了 `team_seeds` / `group_matches` / `finalized`，
// 说明这条通道存在。这里把能读到的**全部字段**原样落成文件，用来回答：
//   1. 每个杯赛记录里到底有哪些字段（按候选名逐个探测，能读到的才写）；
//   2. 大师赛/挑战者杯的参赛队与最终名次（`statistics` / `groups` 的结构）；
//   3. 抽签表里 team_id 到队名的映射（拿到 id 就能算出谁是第几名）。
//
// ⚠️ 纯诊断：只 `record_get_json`，不写任何记录、不发新闻、不影响判定。
// 与 1.2.1 删掉的 dump 不同，这里不在每 tick 路径上跑：只在读档时跑一次，
// 之后仅当「有比赛打完 / 赛季滚动」且杯赛签名变化时重跑（见 `maybe_dump_cups`）。
/// 杯赛全量 dump 开关。
///
/// ⚠️ **默认关闭**（2026-11-28 改）：实测读档耗时 3.4 秒里它占 **1520ms（45%）**，
/// 因为它要把 7 个 TournamentCompetition 的整份 JSON + 每个容器的每场比赛
/// （440 场，每场 4 次 FFI）全查一遍。功能上它纯属诊断，玩家侧完全不需要。
///
/// 需要排查杯赛问题时，在存档里放一个 `kpl_dump_on=1` 的键就会打开
/// （`dump_enabled` 检查）。这样诊断能力不丢，日常读档不再付这个代价。
pub(crate) const DUMP_CUPS: bool = false;

/// 诊断 dump 是否启用：编译期开关，或玩家/开发者手动放的存档键。
pub(crate) fn dump_enabled(ctx: &StableServerCtx<'_>) -> bool {
    DUMP_CUPS || ctx.save_get_string("kpl_dump_on").as_deref() == Some("1")
}
/// 诊断文件路径。玩家自己本机跑，写桌面和旧版 dump 一致，方便直接打开。
pub(crate) const CUPS_DUMP_PATH: &str = "C:/Users/Y/Desktop/kpl_sab_cups.txt";
/// 单份 JSON 片段截断长度：`groups` / `statistics` 可能很长，截断只影响可读性。
pub(crate) const CUPS_JSON_CAP: usize = 6000;
/// 整份文件上限，防止某份存档写出几十 MB。
pub(crate) const CUPS_FILE_CAP: usize = 900_000;

/// 按字符边界截断（`truncate` 落在 UTF-8 中间会 panic）。
pub(crate) fn clip_chars(s: &str, cap: usize) -> String {
    if s.len() <= cap {
        return s.to_string();
    }
    match s.char_indices().map(|(i, _)| i).take(cap + 1).last() {
        Some(i) => format!("{}…（截断，共 {} 字节）", &s[..i.min(s.len())], s.len()),
        None => s.to_string(),
    }
}

/// 哪一场杯赛的哪一场对阵：`#match 待定 vs 待定` / `#match A 3:1 B`。
///
/// 淘汰赛槽位在抽签/晋级之前可能是 `{"WinnerOf":N}` / `{"LoserOf":N}`，那类引用
/// 里的数字是**比赛 id**，不是队 id —— 必须能区分，否则会把 `WinnerOf 1260` 印成
/// 「队伍 1260」。这与 `po_team` 的判断口径一致（只认 `Normal`）。
pub(crate) fn cup_match_line(ctx: &StableServerCtx<'_>, mid: usize) -> String {
    // 返回 (team id, 原始 JSON)
    let side = |field: &str| -> (Option<usize>, String) {
        let j = match_side(ctx, mid, field).unwrap_or_default();
        let id = j.find("\"Normal\"").and_then(|p| parse_ids(&j[p..]).first().copied());
        (id, j)
    };
    let (a, aj) = side("team1");
    let (b, bj) = side("team2");
    let label = |id: Option<usize>, raw: &str| match id {
        Some(t) => team_name(ctx, t),
        None if raw.is_empty() => "空".to_string(),
        None => format!("待定({})", clip_chars(raw, 40)),
    };
    let date = match_date(ctx, mid);
    let day = if date.len() >= 10 { &date[..10] } else { &date };
    match match_result(ctx, mid) {
        Some((_, s1, s2)) => format!(
            "#{mid} {day} {} {s1}:{s2} {}",
            label(a, &aj),
            label(b, &bj)
        ),
        None => format!("#{mid} {day} {} vs {}（未打）", label(a, &aj), label(b, &bj)),
    }
}

/// 探测一条记录上哪些字段名能读到。返回值按输入顺序排列，读不到的写 `None`。
pub(crate) fn cup_probe_fields(ctx: &StableServerCtx<'_>, kind: RecordKindV1, id: usize, names: &[&str]) -> String {
    let mut out = String::new();
    for n in names {
        let got = ctx.record_get_json(kind, id, n);
        match got {
            None => out.push_str(&format!("  {n}: <读不到>\n")),
            Some(j) => out.push_str(&format!("  {n}: {}\n", clip_chars(&j, CUPS_JSON_CAP))),
        }
    }
    out
}

/// 把杯赛记录整份 dump 到桌面文件。纯只读；失败时把原因写进 `kpl_diag_cups` 存档键。
pub(crate) fn dump_cups(ctx: &mut StableServerCtx<'_>) {
    if !dump_enabled(ctx) {
        return;
    }
    let mut out = String::new();
    out.push_str("=== TFM2 KPL 杯赛诊断（纯只读）===\n");

    // 记录表规模：先确认这些 kind 在服务器上下文里到底有没有数据。
    let kinds: [(&str, RecordKindV1); 5] = [
        ("Tournament", RecordKindV1::Tournament),
        ("TournamentCompetition", RecordKindV1::TournamentCompetition),
        ("LeagueCompetition", RecordKindV1::LeagueCompetition),
        ("Match", RecordKindV1::Match),
        ("Team", RecordKindV1::Team),
    ];
    for (label, kind) in kinds {
        out.push_str(&format!("{label} 记录数 = {}\n", ctx.record_ids(kind).len()));
    }

    // ---- Tournament：赛事定义（类型/名称/年份等） ----
    let mut tids = ctx.record_ids(RecordKindV1::Tournament);
    tids.sort_unstable();
    out.push_str(&format!("\n===== Tournament（{} 条）=====\n", tids.len()));
    let t_fields = [
        "name",
        "full_name",
        "type",
        "kind",
        "year",
        "region_id",
        "prize_money",
        "competitions",
    ];
    for tid in tids {
        out.push_str(&format!("\n-- Tournament {tid} --\n"));
        out.push_str(&cup_probe_fields(ctx, RecordKindV1::Tournament, tid, &t_fields));
        if out.len() > CUPS_FILE_CAP {
            break;
        }
    }

    // ---- TournamentCompetition：一届杯赛（参赛队/小组/淘汰赛/结果） ----
    let mut cids = ctx.record_ids(RecordKindV1::TournamentCompetition);
    cids.sort_unstable();
    out.push_str(&format!(
        "\n===== TournamentCompetition（{} 条）=====\n",
        cids.len()
    ));
    let c_fields = [
        "name",
        "full_name",
        "tournament_id",
        "type",
        "year",
        "region_id",
        "finalized",
        "team_seeds",
        "groups",
        "statistics",
        "group_matches",
        "tournament_matches",
        "matches",
        "standings",
        "winner",
        "runner_up",
        "ranked_team_ids",
        "prize_money",
    ];
    for cid in cids {
        out.push_str(&format!("\n-- TournamentCompetition {cid} --\n"));
        // 整份记录（`""` = 整条）先来一份，字段名探测再补细节。
        match ctx.record_get_json(RecordKindV1::TournamentCompetition, cid, "") {
            Some(j) => out.push_str(&format!("整条: {}\n", clip_chars(&j, CUPS_JSON_CAP))),
            None => out.push_str("整条: <读不到>\n"),
        }
        out.push_str(&cup_probe_fields(
            ctx,
            RecordKindV1::TournamentCompetition,
            cid,
            &c_fields,
        ));
        // 小组赛 / 淘汰赛每一场的真实对阵与比分。
        //
        // 只写 id 列表是不够的：要还原「谁是第几名」必须知道每场谁打谁、谁赢。
        // 记录里只有 `group_matches` / `tournament_matches` 两个 id 数组，
        // 具体对阵在 Match 记录上（本 mod 读 Match 一直是通的）。
        for (label, field) in [
            ("小组赛", "group_matches"),
            ("淘汰赛", "tournament_matches"),
        ] {
            let Some(mj) = ctx.record_get_json(RecordKindV1::TournamentCompetition, cid, field)
            else {
                continue;
            };
            let mids = parse_ids(&mj);
            out.push_str(&format!("  [{label}] {} 场：\n", mids.len()));
            for mid in mids {
                out.push_str(&format!("    {}\n", cup_match_line(ctx, mid)));
                if out.len() > CUPS_FILE_CAP {
                    break;
                }
            }
        }
        if out.len() > CUPS_FILE_CAP {
            out.push_str("\n…（达到文件上限，后续杯赛未写入）\n");
            break;
        }
    }

    // ---- 每个联赛容器的 standings + playoffs ----
    //
    // 做「全球年总积分榜」要先知道其它 5 个赛区的名次从哪来。引擎给每个
    // LeagueCompetition 写 standings（胜/负/比分）和 playoffs（8 个槽位），
    // 但**槽位顺序属于引擎内部约定**，没实测过不能猜（猜错就是整套名次错位，
    // 而且不会报错）。这里把槽位原样打出来，并给出每场的双方与比分。
    out.push_str("\n===== LeagueCompetition（standings + playoffs）=====\n");
    let mut lcids = ctx.record_ids(RecordKindV1::LeagueCompetition);
    lcids.sort_unstable();
    for cid in lcids {
        let league = comp_league_name(ctx, cid).unwrap_or_else(|| "?".into());
        let ty = ctx
            .record_get_string(RecordKindV1::LeagueCompetition, cid, "league_type")
            .unwrap_or_else(|| "?".into());
        let fin = is_finalized(ctx, cid);
        let rows = ctx
            .record_get_json(RecordKindV1::LeagueCompetition, cid, "standings")
            .map(|j| parse_standings(&j))
            .unwrap_or_default();
        let mids = comp_mids(ctx, cid).unwrap_or_default();
        let played = mids.iter().filter(|&&m| is_played(ctx, m)).count();
        out.push_str(&format!(
            "\n-- LeagueCompetition {cid} [{league}] type={ty} finalized={fin} 常规赛 {played}/{} --\n",
            mids.len()
        ));
        for (i, r) in rows.iter().enumerate() {
            out.push_str(&format!(
                "  #{:<2} {} ({}) {}-{}  set {}-{}\n",
                i + 1,
                team_name(ctx, r.team),
                r.team,
                r.win,
                r.lose,
                r.set_win,
                r.set_lose
            ));
        }
        let Some(poj) =
            ctx.record_get_json(RecordKindV1::LeagueCompetition, cid, "playoffs")
        else {
            out.push_str("  playoffs: <读不到>\n");
            continue;
        };
        let poms = parse_ids(&poj);
        out.push_str(&format!("  季后赛槽位 {} 个：\n", poms.len()));
        for (slot, mid) in poms.into_iter().enumerate() {
            out.push_str(&format!("    slot{slot}: {}\n", cup_match_line(ctx, mid)));
        }
        if out.len() > CUPS_FILE_CAP {
            out.push_str("\n…（达到文件上限，后续联赛未写入）\n");
            break;
        }
    }

    // ---- 年总积分榜（春 + 挑战者杯/大师赛 + 夏）----
    // 这是本功能的目标产物。放在队名映射之前，保证即使后面被文件上限截断，
    // 积分榜也完整落盘。
    out.push_str("\n===== 年总积分榜（春 + 挑 + 夏，只算各赛区主联赛）=====\n");
    let mut trace = String::new();
    let table = annual_table(ctx, &mut trace);
    // 逐步轨迹先写：榜为空时，只有这一段能分清「名次没算出来」和「算出来是空」。
    out.push_str("-- 计算轨迹 --\n");
    out.push_str(&trace);
    if table.is_empty() {
        out.push_str("（空：各主联赛名次都还没跑出来）\n");
    } else {
        out.push_str("名次\t总分\t春\t挑\t夏\t赛区\t队伍\n");
        let mut cup_seen = 0usize;
        for (i, r) in table.iter().enumerate() {
            if r.cup > 0 {
                cup_seen += 1;
            }
            out.push_str(&format!(
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                i + 1,
                r.total(),
                r.spring,
                r.cup,
                r.summer,
                r.region,
                team_name(ctx, r.team)
            ));
        }
        out.push_str(&format!(
            "（共 {} 队；其中挑战者杯得分 {cup_seen} 队）\n",
            table.len()
        ));
    }

    // ---- team id → 队名映射：分析名次时不用再回头翻存档 ----
    out.push_str("\n===== 队名映射（id → 名称 / 联赛 / 赛区）=====\n");
    let mut teams = ctx.record_ids(RecordKindV1::Team);
    teams.sort_unstable();
    for t in teams {
        let league = team_league(ctx, t)
            .map(|l| l.to_string())
            .unwrap_or_else(|| "?".into());
        out.push_str(&format!(
            "{t}\t{}\tleague={league}\n",
            team_name(ctx, t)
        ));
        if out.len() > CUPS_FILE_CAP {
            out.push_str("…（队名映射被截断）\n");
            break;
        }
    }

    // ---- 年总资格赛状态 ----
    //
    // 这段是为了回答「资格赛到底排下去没有」。存档是自定义二进制格式，
    // `grep qual_setup` 一律搜不到 —— 对照实测：确定存在的 `kpl_annual_board`
    // 在同一个存档里同样搜到 0 次（TFM2 魔数 + 变长编码，键名不按明文存）。
    // 所以**只能**由 mod 自己把状态读出来，不能靠文本搜索下结论。
    out.push_str("\n===== 年总资格赛（擂台赛）状态 =====\n");
    out.push_str(&format!(
        "夏季总决赛全部打完 = {}\n",
        summer_finals_all_done(ctx)
    ));
    out.push_str(&summer_finals_report(ctx));
    // 存档**全部键**里和资格赛/年总相关的那些。比逐个 `save_get_string` 可靠：
    // 能看出有没有历史版本留下的、名字和当前代码不一样的键。
    {
        let all = ctx.save_keys();
        let mut hits: Vec<&String> = all
            .iter()
            .filter(|k| k.starts_with("qual") || k.contains("qual") || k.starts_with("kpl_"))
            .collect();
        hits.sort();
        out.push_str(&format!("存档键总数 = {}，相关键 {} 个:\n", all.len(), hits.len()));
        for k in hits {
            let v = ctx.save_get_string(k).unwrap_or_default();
            out.push_str(&format!(
                "  {k} (len={}) {}\n",
                v.len(),
                v.chars().take(160).collect::<String>().replace('\n', "\\n")
            ));
        }
    }
    {
        let tag0 = sab_comps(ctx)
            .or_else(|| sab_comps_all(ctx))
            .and_then(|c| comp_mids(ctx, c.s))
            .and_then(|v| v.first().copied());
        out.push_str(&format!("本季 tag = {:?}\n", tag0));
        if let Some(tag) = tag0 {
            for k in ["setup", "mids", "masters", "elite", "day", "final"] {
                let key = format!("{QUAL_SLOT_PREFIX}{k}_{}", tag);
                let v = ctx.save_get_string(&key);
                out.push_str(&format!(
                    "  {key} = {}\n",
                    match &v {
                        None => "<不存在>".to_string(),
                        Some(s) => format!("存在 len={} 值={}", s.len(), &s[..s.len().min(120)]),
                    }
                ));
            }
            // 存档里的键查完了，再查**孤儿池现状**：旧版若在 `setup_qualification`
            // 中途失败（找了比赛、改了队名、但没写 setup 键），那些比赛就会留在
            // 「已改队伍、日期还是 2099」的半完成状态，谁都不会再碰它们。
            {
                // 必须是**全量**计数。旧代码写 `find_orphan_matches(ctx, 40)`，
                // 返回的是「凑够 40 就停」，于是每次诊断都打印「可借 40 场」——
                // 看着像池子快干了，实测真实池子是 468 场（2026-11-27）。
                let orphan_n = count_orphan_matches(ctx);
                out.push_str(&format!(
                    "  孤儿池可借 {orphan_n} 场（要 {} 场）\n",
                    MASTERS_SIZE * ELITE_SIZE
                ));
                // 找「日期不是 2099 但也没被任何容器引用」的可疑比赛 —— 那正是
                // 半完成状态的指纹。
                let mut used: std::collections::HashSet<usize> = Default::default();
                for cid in ctx.record_ids(RecordKindV1::LeagueCompetition) {
                    for f in ["matches", "playoffs"] {
                        if let Some(j) = ctx.record_get_json(RecordKindV1::LeagueCompetition, cid, f) {
                            used.extend(parse_ids(&j));
                        }
                    }
                }
                for cid in ctx.record_ids(RecordKindV1::TournamentCompetition) {
                    for f in ["matches", "group_matches", "tournament_matches"] {
                        if let Some(j) = ctx.record_get_json(RecordKindV1::TournamentCompetition, cid, f) {
                            used.extend(parse_ids(&j));
                        }
                    }
                }
                let mut suspicious = Vec::new();
                for mid in ctx.record_ids(RecordKindV1::Match) {
                    if used.contains(&mid) || is_played(ctx, mid) {
                        continue;
                    }
                    let d = match_date(ctx, mid);
                    // 未来日期 + 没挂容器 + 没打过 = 非常像资格赛遗留。
                    if !d.starts_with("2099") && d.as_str() > "2026-10-01" {
                        suspicious.push((mid, d));
                    }
                }
                suspicious.sort_by(|a, b| a.1.cmp(&b.1));
                out.push_str(&format!("  未挂容器但日期>2026-10-01 的比赛 {} 场:\n", suspicious.len()));
                for (mid, d) in suspicious.iter().take(12) {
                    out.push_str(&format!(
                        "    #{mid} {d} {} vs {}\n",
                        ctx.record_get_json(RecordKindV1::Match, *mid, "team1").unwrap_or_default(),
                        ctx.record_get_json(RecordKindV1::Match, *mid, "team2").unwrap_or_default()
                    ));
                }
            }
            match qual_state(ctx, tag) {
                None => out.push_str("  qual_state = None\n"),
                Some(st) => {
                    let played = st
                        .mids
                        .iter()
                        .filter(|&&m| is_played(ctx, m))
                        .count();
                    out.push_str(&format!(
                        "  qual_state: {} 场，已打 {} 场，起始日 {}\n",
                        st.mids.len(),
                        played,
                        st.start_day
                    ));
                    out.push_str(&format!(
                        "  大师组 {:?}\n  精英组 {:?}\n",
                        st.masters, st.elite
                    ));
                    // 对质：`qual_mids_{tag}` 原文 vs `qual_state().mids`。
                    // 2026-11-25 实测出现「存档里是 53..88、state 里是 89,143..」的不一致，
                    // 必须原样打出来才能判断是读错 key 还是存档被覆盖。
                    out.push_str(&format!(
                        "  【对质】qual_mids_{tag} 原文 = {}\n",
                        ctx.save_get_string(&format!("{QUAL_SLOT_PREFIX}mids_{}", tag))
                            .map(|v| v.chars().take(200).collect::<String>())
                            .unwrap_or_else(|| "<不存在>".into())
                    ));
                    out.push_str(&format!(
                        "  【对质】qual_state.mids 前6 = {:?}\n",
                        st.mids.iter().take(6).collect::<Vec<_>>()
                    ));
                    out.push_str(&format!(
                        "  【对质】st.pairs.len() = {} / st.mids.len() = {}\n",
                        st.pairs.len(),
                        st.mids.len()
                    ));
                    // 全部 36 场的配对与结果（原来只打 6 场，看不出「同组互打」是否存在）。
                    for (i, &m) in st.mids.iter().enumerate() {
                        let (a, b) = st.pairs.get(i).copied().unwrap_or((0, 0));
                        out.push_str(&format!(
                            "    [{i:>2}] #{m} {} {}({}) vs {}({}) -> {:?}\n",
                            match_date(ctx, m),
                            team_name(ctx, a),
                            qual_group_of(&st, a),
                            team_name(ctx, b),
                            qual_group_of(&st, b),
                            match_result(ctx, m)
                        ));
                    }
                    for (i, &m) in st.mids.iter().take(6).enumerate() {
                        out.push_str(&format!(
                            "    #{m} {} {} vs {} -> {:?}\n",
                            match_date(ctx, m),
                            team_name(ctx, st.pairs.get(i).map(|p| p.0).unwrap_or(0)),
                            team_name(ctx, st.pairs.get(i).map(|p| p.1).unwrap_or(0)),
                            match_result(ctx, m)
                        ));
                    }
                }
            }
        }
    }

    // ===== 年总（Champions）开赛日 =====
    // 用户问的是「年总赛程的开赛日」。引擎把所有比赛的排期放在全局
    // YearSchedule 的 schedules 里（每条 `["日期",{"LeagueMatch":{...}}]`），
    // 年总开赛日就在其中。这里把与年总容器/冠军赛相关的条目原样倒出来。
    out.push_str("\n===== 年总（Champions）开赛日 =====\n");
    {
        let comps = champions_comps(ctx);
        out.push_str(&format!(
            "Champions 容器 = {:?}（{} 个）\n",
            comps,
            comps.len()
        ));
        let mut champ_mids: Vec<usize> = Vec::new();
        for &cid in &comps {
            for field in ["matches", "group_matches", "tournament_matches"] {
                if let Some(j) =
                    ctx.record_get_json(RecordKindV1::TournamentCompetition, cid, field)
                {
                    let ids = parse_ids(&j);
                    out.push_str(&format!("  容器{cid} {field} = {} 场\n", ids.len()));
                    champ_mids.extend(ids);
                }
            }
        }
        // 引擎的排期表：逐条列出（条数有限，全列）。
        let sids = ctx.record_ids(RecordKindV1::YearSchedule);
        out.push_str(&format!("YearSchedule 记录数 = {}\n", sids.len()));
        for sid in sids {
            let Some(sched) =
                ctx.record_get_json(RecordKindV1::YearSchedule, sid, "schedules")
            else {
                out.push_str(&format!("  sid{sid}: 读不到 schedules\n"));
                continue;
            };
            out.push_str(&format!("  sid{sid}: {} 字节\n", sched.len()));
            // 直接扫所有 `["日期",{...}]` 条目，按日期收集事件类型。
            let mut i = 0usize;
            let mut last_day = String::new();
            let mut kinds: std::collections::BTreeMap<String, (usize, String, String)> =
                Default::default();
            while let Some(p) = sched[i..].find("[\"") {
                let p = i + p;
                let Some(q) = sched[p + 2..].find('"') else { break };
                let day = sched[p + 2..p + 2 + q].to_string();
                let Some(rb) = sched[p..].find('{') else { break };
                let brace = p + rb;
                let kind: String = if sched[brace..].starts_with("{\"LeagueMatch\"") {
                    "LeagueMatch".to_string()
                } else {
                    let e = sched[brace..].find('"').map(|x| brace + x + 1).unwrap_or(brace);
                    let f = sched[e..].find('"').map(|x| e + x).unwrap_or(e);
                    sched[e..f].to_string()
                };
                let e = kinds
                    .entry(kind.clone())
                    .or_insert((0, day.clone(), day.clone()));
                e.0 += 1;
                if day < e.1 {
                    e.1 = day.clone();
                }
                if day > e.2 {
                    e.2 = day.clone();
                }
                if day > last_day {
                    last_day = day.clone();
                }
                i = brace + 1;
            }
            for (k, (n, first, last)) in &kinds {
                out.push_str(&format!(
                    "    {k}: {n} 条, 最早 {first}, 最晚 {last}\n"
                ));
            }
            out.push_str(&format!("    全年最晚日期 = {last_day}\n"));

            // 年总真实开赛日：`DrawingTournamentGroup{"ty":"Champions"}` 之后、
            // 第一条 `TournamentGroupMatch` 的日期。这是引擎自己的排期，比
            // 「拿容器里最早一场往前推」可靠（容器要到抽签日才建，抽签前恒空）。
            let mut champ_draw_day: Option<String> = None;
            let mut champ_first_match: Option<String> = None;
            let mut champ_draw_ko: Option<String> = None;
            let mut scan = 0usize;
            while let Some(p) = sched[scan..].find("[\"") {
                let p = scan + p;
                let Some(q) = sched[p + 2..].find('"') else { break };
                let day = sched[p + 2..p + 2 + q].to_string();
                let Some(rb) = sched[p..].find('{') else { break };
                let brace = p + rb;
                if sched[brace..].starts_with("{\"DrawingTournamentGroup\"")
                    && sched[brace..].contains("\"Champions\"")
                {
                    if champ_draw_day.as_ref().map_or(true, |d| day < *d) {
                        champ_draw_day = Some(day.clone());
                    }
                } else if sched[brace..].starts_with("{\"DrawingTournament\"")
                    && sched[brace..].contains("\"Champions\"")
                {
                    if champ_draw_ko.as_ref().map_or(true, |d| day < *d) {
                        champ_draw_ko = Some(day.clone());
                    }
                } else if sched[brace..].starts_with("{\"TournamentGroupMatch\"")
                    && champ_draw_day.as_deref().map_or(false, |d| day.as_str() >= d)
                    && champ_first_match.as_deref().map_or(true, |d| day.as_str() < d)
                {
                    champ_first_match = Some(day.clone());
                }
                scan = brace + 1;
            }
            out.push_str(&format!(
                "  年总: 分组抽签 = {:?}  首场小组赛 = {:?}  淘汰赛抽签 = {:?}\n",
                champ_draw_day, champ_first_match, champ_draw_ko
            ));
            // 同时报出当前 `qual_start_day()` 会算出什么，用来对照。
            out.push_str(&format!(
                "  qual_start_day() 现值 = {}\n",
                qual_start_day(ctx)
            ));
            // 整套赛季末排期（从夏季总决赛正推）。玩家核对：「这个日期是我要的吗」。
            match summer_final_day(ctx).and_then(|d| {
                SeasonTail::from_summer_final(&d).map(|t| (d, t))
            }) {
                Some((sf, t)) => {
                    out.push_str(&format!("  夏季总决赛日 = {sf}\n"));
                    out.push_str("  ---- 赛季末排期（最差情形）----\n");
                    for (label, a, b) in [
                        ("擂台赛", &t.qual_start, &t.qual_end),
                        ("同分BO1", &t.bo1_start, &t.bo1_end),
                        ("突围赛", &t.breaker_day, &t.breaker_day),
                        ("抽签", &t.draw_day, &t.draw_day),
                        ("小组赛", &t.group_start, &t.group_end),
                        ("淘汰赛", &t.ko_start, &t.ko_end),
                    ] {
                        out.push_str(&format!("    {label}: {a} ~ {b}\n"));
                    }
                    out.push_str(&format!(
                        "    最差结束 {}（要求 = 当年 12-31）\n",
                        t.ko_end
                    ));
                }
                None => out.push_str("  赛季末排期: 夏季总决赛日读不到，无法正推\n"),
            }

            // 年总相关的每一条原始条目（DrawingTournament / TournamentMatch /
            // TournamentGroupMatch / DrawingTournamentGroup），按日期排序原样倒出。
            // 只有看到 `tournament_id` 或 `index` 才能认出哪条属于 Champions。
            let mut rows: Vec<(String, String, String)> = Vec::new(); // (day, kind, json)
            let mut j = 0usize;
            while let Some(p) = sched[j..].find("[\"") {
                let p = j + p;
                let Some(q) = sched[p + 2..].find('"') else { break };
                let day = sched[p + 2..p + 2 + q].to_string();
                let Some(rb) = sched[p..].find('{') else { break };
                let brace = p + rb;
                let kind: String = if sched[brace..].starts_with("{\"LeagueMatch\"") {
                    "LeagueMatch".to_string()
                } else {
                    let e = sched[brace..].find('"').map(|x| brace + x + 1).unwrap_or(brace);
                    let f = sched[e..].find('"').map(|x| e + x).unwrap_or(e);
                    sched[e..f].to_string()
                };
                if kind.starts_with("DrawingTournament")
                    || kind.starts_with("Tournament")
                    || kind.starts_with("LeaguePlayoff")
                {
                    // 一条事件的正文：从 '{' 到配平的 '}'。
                    let mut depth = 0i32;
                    let mut end = brace;
                    for (off, ch) in sched[brace..].char_indices() {
                        match ch {
                            '{' => depth += 1,
                            '}' => {
                                depth -= 1;
                                if depth == 0 {
                                    end = brace + off + 1;
                                    break;
                                }
                            }
                            _ => {}
                        }
                    }
                    rows.push((day, kind, sched[brace..end].to_string()));
                }
                j = brace + 1;
            }
            rows.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
            out.push_str(&format!("    逐条（{} 条）：\n", rows.len()));
            for (day, kind, js) in rows.iter().take(160) {
                out.push_str(&format!(
                    "      {day} {kind} {}\n",
                    js.chars().take(150).collect::<String>()
                ));
            }
        }
        // 年总容器里的比赛逐场列日期（有容器时）。
        for mid in champ_mids.iter().take(64) {
            out.push_str(&format!(
                "    #{mid} {} {} vs {} played={}\n",
                match_date(ctx, *mid),
                ctx.record_get_json(RecordKindV1::Match, *mid, "team1").unwrap_or_default(),
                ctx.record_get_json(RecordKindV1::Match, *mid, "team2").unwrap_or_default(),
                is_played(ctx, *mid)
            ));
        }
    }

    write_cup_dump(ctx, &out);
}

/// 杯赛状态的**便宜签名**：只数「每个杯赛 finalize 了没 + 打了几场」，
/// 不读 `groups` / `statistics` 那种大 JSON。用来判断要不要重新 dump。
///
/// 为什么需要它：大师赛 5 月底才开打、6 月底才出结果，而玩家通常是赛季中间读档
/// 进游戏的。只在 `on_server_start` dump 一次，拿到的很可能是「还没抽签」的空记录，
/// 那份文件不能回答「谁进了大师赛前几名」。所以每次有 MatchFinished / SeasonRollover
/// 时比一次签名，一旦杯赛状态变了就重新落盘。
///
/// ⚠️ 签名**必须**含格式版本号（`CUPS_FORMAT_VER`）：否则升级 mod 后 dump 格式变了，
/// 但杯赛状态没变 ⇒ 签名相同 ⇒ 永远不重写，桌面上留着上一版格式的陈旧文件。
/// 2026-11-24 实测踩过：1.6.13 → 1.6.14 读档后文件 mtime 停在旧时间，看的人会以为
/// 新代码没生效（实际是门控把它挡了）。
///
/// 签名还包含主联赛季后赛进度：年总积分榜要等夏季季后赛打完才有夏季分，
/// 只盯杯赛会让榜在赛季末该刷新时不刷新。
pub(crate) const CUPS_FORMAT_VER: u32 = 7;

pub(crate) fn cup_signature(ctx: &StableServerCtx<'_>) -> String {
    let mut s = format!("v{CUPS_FORMAT_VER};");
    // 主联赛季后赛进度（年总积分榜的输入之一）。
    for (league, _) in ANNUAL_PRIMARY_LEAGUES {
        for ty in ["Spring", "Summer"] {
            let state = match find_comp(ctx, league, ty, &mut String::new()) {
                None => "none".to_string(),
                Some(cid) => {
                    let n = comp_playoff_ids(ctx, cid)
                        .map(|p| p.iter().filter(|&&m| is_played(ctx, m)).count())
                        .unwrap_or(0);
                    format!("{cid}:{n}")
                }
            };
            s.push_str(&format!("{league}{ty}={state};"));
        }
    }
    let mut cids = ctx.record_ids(RecordKindV1::TournamentCompetition);
    cids.sort_unstable();
    for cid in cids {
        let fin = ctx
            .record_get_json(RecordKindV1::TournamentCompetition, cid, "finalized")
            .unwrap_or_default();
        let mut played = 0usize;
        let mut total = 0usize;
        for field in ["group_matches", "tournament_matches"] {
            if let Some(j) =
                ctx.record_get_json(RecordKindV1::TournamentCompetition, cid, field)
            {
                let ids = parse_ids(&j);
                total += ids.len();
                played += ids.iter().filter(|&&m| is_played(ctx, m)).count();
            }
        }
        s.push_str(&format!("{cid}:{fin}:{played}/{total};"));
    }
    s
}

/// 读档（`on_server_start`）时的调用点：**无条件**重写一份。
///
/// 签名门控只该省「每 tick 重复写」的开销，不该省「读档时那一次」。读档时无条件
/// 重写，才能保证桌面上那份文件一定由当前版本的代码生成。
pub(crate) fn dump_cups_on_load(ctx: &mut StableServerCtx<'_>) {
    // ⚠️ **`maybe_qualification` 必须排在 `publish_qual_board` 之前。**
    // 2026-11-25 实测踩过：旧顺序是先 publish 再 maybe_qualification，于是
    // 读档那一刻面板数据被写成 `v1\tnone`（那时还没布置），而
    // `publish_qual_board` 下一次只在「有比赛打完」时才被调用 —— 玩家读档后
    // 没打比赛，面板上的大师/精英两榜就一直是空的，看起来像「资格赛没排」。
    //
    // 推进一次资格赛。`maybe_qualification` 平时只在 `cup_may_have_moved`
    // （有比赛打完）时调用；而新判据要等「所有赛区夏季总决赛都打完」—— 那一刻
    // 往往正是**最后一场比赛**，此后没有新事件，函数再也不会被调用 ⇒ 资格赛
    // 永远排不出来（时序死锁）。内部靠 `qual_setup_*` 幂等，重复调用只读几个
    // 存档键就返回。
    let mut t = std::time::Instant::now();
    maybe_qualification(ctx);
    let q = t.elapsed().as_millis();
    t = std::time::Instant::now();
    // 年总积分榜给客户端面板用，和诊断文件是否开启无关，必须**始终**发布。
    publish_annual_board(ctx);
    let ab = t.elapsed().as_millis();
    t = std::time::Instant::now();
    // SAB 三组当前积分同理（面板的「常规赛」页）。
    publish_sab_board(ctx);
    let sb = t.elapsed().as_millis();
    t = std::time::Instant::now();
    // 资格赛两组战绩（面板年总页右侧的两块小榜）。必须在上一步之后。
    publish_qual_board(ctx);
    let qb = t.elapsed().as_millis();
    t = std::time::Instant::now();
    // 突围赛页（对阵 + 挑人候选）。同样必须在上一步之后 —— 读档时资格赛
    // 可能正好在这一刻定稿并布置突围赛；发布排在前面会留下 `v1\tnone`，
    // 而 tick 路径上的发布要等下一场比赛打完才跑，玩家读档后不打比赛就
    // 永远看不到突围赛对阵和挑人按钮。
    publish_breaker_board(ctx);
    let bb = t.elapsed().as_millis();
    maybe_rebalance_champions_groups(ctx);
    set_champions_bo(ctx);
    sync_annual_rotation_if_needed(ctx, true);
    if PERF_LOG {
        po_log_file(&format!(
            "[onload] qual={q} annual_board={ab} sab_board={sb} qual_board={qb} breaker_board={bb}"
        ));
    }
    if !dump_enabled(ctx) {
        return;
    }
    dump_cups(ctx);
    ctx.save_set_string("kpl_diag_cups_sig", &cup_signature(ctx));
}

/// tick 路径上的调用点：签名变了才重新 dump。
pub(crate) fn maybe_dump_cups(ctx: &mut StableServerCtx<'_>) {
    if !dump_enabled(ctx) {
        return;
    }
    let sig = cup_signature(ctx);
    if ctx.save_get_string("kpl_diag_cups_sig").as_deref() == Some(sig.as_str()) {
        return;
    }
    dump_cups(ctx);
    ctx.save_set_string("kpl_diag_cups_sig", &sig);
}

/// 落盘并把结果写进存档键 `kpl_diag_cups`。
///
/// 写文件失败时**必须**留下痕迹：这段诊断的唯一价值就是「看一眼就知道杯赛长啥样」，
/// 要是它自己静默失败（路径不可写、沙箱拦截），看文件的人只会以为「杯赛没数据」，
/// 那又回到 11-23 那个错误结论上去了。所以成功/失败都落一条存档键。
pub(crate) fn write_cup_dump(ctx: &mut StableServerCtx<'_>, out: &str) {
    let msg = match std::fs::write(CUPS_DUMP_PATH, out.as_bytes()) {
        Ok(()) => format!(
            "ok path={CUPS_DUMP_PATH} bytes={} tournaments={} cups={}\n",
            out.len(),
            // 用同一套口径再数一遍（会命中 tick 缓存，不额外开销）。
            ctx.record_ids(RecordKindV1::Tournament).len(),
            ctx.record_ids(RecordKindV1::TournamentCompetition).len()
        ),
        Err(e) => format!("写文件失败 path={CUPS_DUMP_PATH} err={e}\n"),
    };
    ctx.save_set_string("kpl_diag_cups", &msg);
}
