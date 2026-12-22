use crate::*;

// ======================= 席位身份层（自建队兼容 / 改名自愈 / 临时席位） =======================
//
// 2026-12-16 用户拍板：自建队（Expansion）挂 K甲、每赛季末打席位赛争 2 个临时席位
// （K甲前 2 各打一个持有者，BO7），胜者当席位持有者、败者下 K甲；真队被玩家改名后
// 要能自动认回；**绝不能影响其它联赛的自建队**。
//
// 因此所有新判定只在「CN 联赛」（region_id == 1 或 5：TACC/TACC2/TACJ/TACJ2）内生效：
//   - 队名白名单（roster_for 18 队 / FILLER_TEAM_NAMES 12 队）原来就只匹配 CN 队；
//   - kpl_real 的 logo tag（t10..t79）认回只在 CN 联赛内读；
//   - `temp_seat_holder`（临时席位持有者 id）与 `player_team_id(0)` 只把 CN 队
//     算成席位队 / 玩家队。
// 其它联赛（region 0/2/3/4）的自建队一律按原名走旧逻辑，返回 Seat::Other。
//
// kpl_real data_setting 实测映射（logo → 队名；18 真队 + 12 挂名队）。
pub(crate) const KPL_LOGO_NAMES: &[(&str, &str)] = &[
    ("t10", "南通Hero久竞"), ("t11", "北京JDG"), ("t12", "深圳DYG"), ("t13", "长沙TES.A"),
    ("t14", "苏州KSG"), ("t15", "杭州LGD.NBW"), ("t16", "武汉GK"), ("t17", "深圳TCG"),
    ("t18", "杭州ZQ"), ("t19", "上海DSM"), ("t50", "上海RNG.M"), ("t51", "济南RW侠"),
    ("t52", "深圳KLG"), ("t53", "重庆狼队"), ("t54", "北京WB"), ("t55", "广州TTG"),
    ("t56", "南昌RF"), ("t57", "苏州LSG"), ("t58", "厦门VG"), ("t59", "重庆YTG"),
    ("t70", "佛山DRG"), ("t71", "成都AG超玩会"), ("t72", "武汉eStarPro"), ("t73", "西安WE"),
    ("t74", "上海EDG.M"), ("t75", "桐乡情久"), ("t76", "成都MT"), ("t77", "南京HZ"),
    ("t78", "北京SDG"), ("t79", "天津TE"),
];

/// `kpl_real` `data_setting.data_setting` 实测映射（`stadium.name` → 标准队名；18 真队 + 12 挂名队）。
/// 30 支 CN S/A/B 队各自独占主场名且与 K甲（`TACJ2`）10 队零重叠；仅在确认存档已装 `kpl_real`
/// (`has_kpl_real_signals`) 后启用，绝不误认原版存档。
pub(crate) const KPL_STADIUM_NAMES: &[(&str, &str)] = &[
    ("Royal Palace Arena", "北京JDG"),
    ("Dragon Arena", "南通Hero久竞"),
    ("Flame Arena", "苏州KSG"),
    ("Sentinel Arena", "深圳DYG"),
    ("Summit Hall", "杭州LGD.NBW"),
    ("Crimson Center", "长沙TES.A"),
    ("Deepblue Arena", "深圳TCG"),
    ("Jade Garden Arena", "武汉GK"),
    ("Cypher Arena", "上海DSM"),
    ("Thunder Dome", "杭州ZQ"),
    ("Indigo Arena", "广州TTG"),
    ("Gravity Arena", "重庆狼队"),
    ("Diamond Arena", "济南RW侠"),
    ("Dawn Arena", "北京WB"),
    ("Valhalla Arena", "深圳KLG"),
    ("Olympus Arena", "上海RNG.M"),
    ("Midnight Arena", "厦门VG"),
    ("Jet Arena", "南昌RF"),
    ("Krypton Arena", "苏州LSG"),
    ("Opal Arena", "重庆YTG"),
    ("Serpent Hall", "成都AG超玩会"),
    ("Gale Hall", "上海EDG.M"),
    ("Ember Arena", "佛山DRG"),
    ("Geo Center", "武汉eStarPro"),
    ("Blazing Arena", "西安WE"),
    ("Yin Center", "桐乡情久"),
    ("Qilin Center", "天津TE"),
    ("Wraith Arena", "北京SDG"),
    ("Scarlet Hall", "南京HZ"),
    ("Astral Arena", "成都MT"),
];

/// 持久化席位身份锚点键：`tid=标准名` 逐行存储。开档首帧固化后，玩家局内随时改队名或换自定义队徽
/// 都不会丢失原有 KPL 固定/临时/挂名身份。
pub(crate) const SEAT_CANON_MAP_KEY: &str = "kpl_seat_canon_map";

pub(crate) fn kpl_logo_name(logo: &str) -> Option<&'static str> {
    KPL_LOGO_NAMES
        .iter()
        .find(|(t, _)| *t == logo)
        .map(|(_, n)| *n)
}

pub(crate) fn kpl_stadium_name(stadium: &str) -> Option<&'static str> {
    KPL_STADIUM_NAMES
        .iter()
        .find(|(s, _)| *s == stadium)
        .map(|(_, n)| *n)
}

pub(crate) fn kpl_logo_for_canon(canon: &str) -> Option<&'static str> {
    KPL_LOGO_NAMES
        .iter()
        .find(|(_, n)| *n == canon)
        .map(|(t, _)| *t)
}

pub(crate) fn kpl_stadium_for_canon(canon: &str) -> Option<&'static str> {
    KPL_STADIUM_NAMES
        .iter()
        .find(|(_, n)| *n == canon)
        .map(|(s, _)| *s)
}

pub(crate) fn is_known_kpl_canon(name: &str) -> bool {
    is_real_kpl(name) || is_filler_team(name)
}

pub(crate) fn parse_seat_canon_map(raw: &str) -> HashMap<usize, String> {
    let mut map = HashMap::new();
    for line in raw.lines() {
        let Some((tid_s, canon_s)) = line.split_once('=') else {
            continue;
        };
        let Ok(tid) = tid_s.trim().parse::<usize>() else {
            continue;
        };
        let canon = canon_s.trim();
        if is_known_kpl_canon(canon) {
            map.insert(tid, canon.to_string());
        }
    }
    map
}

pub(crate) fn format_seat_canon_map(map: &HashMap<usize, String>) -> String {
    let mut entries: Vec<(usize, &str)> = map.iter().map(|(&k, v)| (k, v.as_str())).collect();
    entries.sort_unstable_by_key(|(k, _)| *k);
    entries
        .into_iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// 两个临时席位初始持有队（官方口径 桐乡情久 + 深圳KLG；见 kpl-tfm2-promotion-seats）。
pub(crate) const INITIAL_TEMP_NAMES: &[&str] = &["桐乡情久", "深圳KLG"];

/// 临时席位持有者（team id，有序 2 个）：存档键 `temp_seat_holder`，缺省 = 初始持有队。
pub(crate) const TEMP_SEAT_KEY: &str = "temp_seat_holder";

pub(crate) fn team_logo(ctx: &StableServerCtx<'_>, tid: usize) -> Option<String> {
    if let Some(v) = lock_tick().team_logo.get(&tid).cloned() {
        return v;
    }
    let v = ctx
        .record_get_string(RecordKindV1::Team, tid, "logo")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    lock_tick().team_logo.insert(tid, v.clone());
    v
}

pub(crate) fn team_stadium_name(ctx: &StableServerCtx<'_>, tid: usize) -> Option<String> {
    if let Some(v) = lock_tick().team_stadium.get(&tid).cloned() {
        return v;
    }
    let v = ctx
        .record_get_string(RecordKindV1::Team, tid, "stadium.name")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    lock_tick().team_stadium.insert(tid, v.clone());
    v
}

pub(crate) fn league_region(ctx: &StableServerCtx<'_>, lid: usize) -> Option<i64> {
    if let Some(v) = lock_played().league_region.get(&lid).copied() {
        return v;
    }
    let v = ctx
        .record_get_json(RecordKindV1::League, lid, "region_id")
        .and_then(|s| s.trim().parse::<i64>().ok());
    lock_played().league_region.insert(lid, v);
    v
}

/// 队伍是否在 CN 联赛（region 1 = TACC/TACC2，region 5 = TACJ/TACJ2）。
pub(crate) fn team_in_cn_league(ctx: &StableServerCtx<'_>, t: usize) -> bool {
    let Some(lid) = team_league(ctx, t) else {
        return false;
    };
    matches!(league_region(ctx, lid), Some(1) | Some(5))
}

/// 队伍是否在 CN S/A/B 主联赛（TACC / TACC2 / TACJ，不含 K甲 TACJ2）。
pub(crate) fn team_in_sab_league(ctx: &StableServerCtx<'_>, t: usize) -> bool {
    let Some(lid) = team_league(ctx, t) else {
        return false;
    };
    ["TACC", "TACC2", "TACJ"]
        .iter()
        .any(|n| league_id_by_name(ctx, n) == Some(lid))
}

/// 存档里是否存在明确的 `kpl_real` 数据包信号（CN 队中至少 12 支具备原名或 `t10..t79` 队徽）。
/// 原版存档计数恒为 0；已装 `kpl_real` 即使有多队同时改名换队徽仍远高于 12。
/// 主场名兜底、持久化锚点与缺口反推都以此为前置闸，确保绝不误认原版存档。
pub(crate) fn has_kpl_real_signals(ctx: &StableServerCtx<'_>) -> bool {
    if let Some(v) = lock_played().kpl_pack_signal {
        return v;
    }
    let mut hits = 0usize;
    for tid in ctx.record_ids(RecordKindV1::Team) {
        if !team_in_cn_league(ctx, tid) {
            continue;
        }
        let name = team_name(ctx, tid);
        let name_hit = is_known_kpl_canon(&name);
        let logo_hit = team_logo(ctx, tid)
            .as_deref()
            .and_then(kpl_logo_name)
            .is_some();
        if name_hit || logo_hit {
            hits += 1;
        }
    }
    let ok = hits >= 12;
    lock_played().kpl_pack_signal = Some(ok);
    ok
}

pub(crate) fn seat_canon_anchor_map(ctx: &StableServerCtx<'_>) -> HashMap<usize, String> {
    if let Some(m) = lock_tick().seat_canon_map.clone() {
        return m;
    }
    let m = ctx
        .save_get_string(SEAT_CANON_MAP_KEY)
        .map(|s| parse_seat_canon_map(&s))
        .unwrap_or_default();
    lock_tick().seat_canon_map = Some(m.clone());
    m
}

/// 基础身份解析（优先级 0..3，无递归，可供 `seat_canonical_name` 的缺口反推与 `temp_holders` 安全调用）：
///   0. 持久化锚点 `kpl_seat_canon_map`（局内任意改名/换自定义队徽后仍稳定认回）；
///   1. 现用队名命中 18 真队 / 12 挂名白名单（若有重名自建队撞名，按锚点/原生队徽/原生主场/SAB归属消歧）；
///   2. CN 联赛内按 `kpl_real` 队徽 `t10..t79` 认回（对**所有**非原名队无条件防劫持消歧，
///      即使玩家走教练生涯跳槽离开自建队，借用真队队徽的 AI 自建队也不会抢占 KPL 固定席位）；
///   3. 已确认装有 `kpl_real` 时，按大厅不可改的原生 `stadium.name` 兜底认回（兼容开局前就同时改名+上传自定义队徽）。
pub(crate) fn seat_canon_base(ctx: &StableServerCtx<'_>, tid: usize) -> Option<String> {
    let cn = team_in_cn_league(ctx, tid);
    if !cn {
        // 明确属于其它赛区（KR/EU/NA/SA）的队伍绝不进入 CN 席位体系，避免外赛区自建队撞名误认。
        if team_league(ctx, tid)
            .and_then(|lid| league_region(ctx, lid))
            .is_some()
        {
            return None;
        }
        let name = team_name(ctx, tid);
        return is_known_kpl_canon(&name).then_some(name);
    }

    let kpl_signals = has_kpl_real_signals(ctx);
    let anchors = if kpl_signals {
        seat_canon_anchor_map(ctx)
    } else {
        HashMap::new()
    };

    // 0. 持久化锚点：一经首帧固化，后续无论玩家怎么改队名/换自定义队徽都锁死对应席位。
    if let Some(canon) = anchors.get(&tid) {
        return Some(canon.clone());
    }

    let all_teams = ctx.record_ids(RecordKindV1::Team);

    // 1. 现用队名直接命中白名单（附带重名消歧：防 K甲 自建队恰好起名撞上现有 KPL 真队/挂名队）。
    let name = team_name(ctx, tid);
    if is_known_kpl_canon(&name) {
        let exp_logo = kpl_logo_for_canon(&name);
        let exp_stadium = kpl_stadium_for_canon(&name);
        let rank_name_claim = |t: usize| {
            let anchor_match = anchors.get(&t).map(|s| s.as_str()) == Some(name.as_str());
            let logo_match =
                exp_logo.is_some() && team_logo(ctx, t).as_deref() == exp_logo;
            let stadium_match = kpl_signals
                && exp_stadium.is_some()
                && team_stadium_name(ctx, t).as_deref() == exp_stadium;
            let in_sab = team_in_sab_league(ctx, t);
            (
                anchor_match,
                logo_match,
                stadium_match,
                in_sab,
                std::cmp::Reverse(t),
            )
        };
        let my_rank = rank_name_claim(tid);
        let outranked = all_teams.iter().copied().any(|other| {
            other != tid
                && team_in_cn_league(ctx, other)
                && (anchors.get(&other).map(|s| s.as_str()) == Some(name.as_str())
                    || (team_name(ctx, other) == name && rank_name_claim(other) > my_rank))
        });
        if !outranked {
            return Some(name);
        }
        return None;
    }

    // 2. CN 联赛内按 kpl_real 队徽 `t10..t79` 认回（对所有队伍无条件防劫持，不局限于当前玩家队）。
    if let Some(logo) = team_logo(ctx, tid) {
        if let Some(canon) = kpl_logo_name(&logo) {
            let exp_stadium = kpl_stadium_for_canon(canon);
            let rank_logo_claim = |t: usize| {
                let stadium_match = kpl_signals
                    && exp_stadium.is_some()
                    && team_stadium_name(ctx, t).as_deref() == exp_stadium;
                let in_sab = team_in_sab_league(ctx, t);
                let not_player = player_cn_team(ctx) != Some(t);
                (stadium_match, in_sab, not_player, std::cmp::Reverse(t))
            };
            let my_rank = rank_logo_claim(tid);
            let claimed_by_other = all_teams.iter().copied().any(|other| {
                if other == tid || !team_in_cn_league(ctx, other) {
                    return false;
                }
                if anchors.get(&other).map(|s| s.as_str()) == Some(canon) {
                    return true;
                }
                if team_name(ctx, other) == canon {
                    return true;
                }
                if kpl_signals
                    && exp_stadium.is_some()
                    && team_stadium_name(ctx, other).as_deref() == exp_stadium
                {
                    return true;
                }
                team_logo(ctx, other).as_deref() == Some(logo.as_str())
                    && rank_logo_claim(other) > my_rank
            });
            if !claimed_by_other {
                return Some(canon.to_string());
            }
        }
    }

    // 3. 已确认安装 `kpl_real` 时，按原生主场名 `stadium.name` 兜底认回
    //    （解决开局大厅同时改队名 + 上传自定义图片队徽导致队徽丢失的问题）。
    if kpl_signals {
        if let Some(stadium) = team_stadium_name(ctx, tid) {
            if let Some(canon) = kpl_stadium_name(&stadium) {
                let claimed_by_other = all_teams.iter().copied().any(|other| {
                    if other == tid || !team_in_cn_league(ctx, other) {
                        return false;
                    }
                    anchors.get(&other).map(|s| s.as_str()) == Some(canon)
                        || team_name(ctx, other) == canon
                        || (team_stadium_name(ctx, other).as_deref() == Some(stadium.as_str())
                            && other < tid)
                });
                if !claimed_by_other {
                    return Some(canon.to_string());
                }
            }
        }
    }

    None
}

/// 队伍的「标准身份名」：在 `seat_canon_base`（锚点 / 原名 / 队徽 / 主场）之上，
/// 追加唯一缺口反推（仅限 S/A/B 主联赛中唯一无法识别的非临时席位队，且 18 真队或 12 挂名恰缺 1 支时）。
/// 认不出返回 None（= 自建队 / 青训队 / 原版英文队名）。
pub(crate) fn seat_canonical_name(ctx: &StableServerCtx<'_>, tid: usize) -> Option<String> {
    if let Some(c) = seat_canon_base(ctx, tid) {
        return Some(c);
    }
    if !has_kpl_real_signals(ctx) || !team_in_sab_league(ctx, tid) {
        return None;
    }
    // 已在 `temp_seat_holder` 存档键里登记的晋级自建队绝不冒领任何原 KPL 队名。
    let raw_holders: Vec<usize> = ctx
        .save_get_string(TEMP_SEAT_KEY)
        .map(|s| {
            s.split(',')
                .filter_map(|x| x.trim().parse::<usize>().ok())
                .collect()
        })
        .unwrap_or_default();
    if raw_holders.contains(&tid) {
        return None;
    }
    let mut present: HashSet<String> = HashSet::new();
    let mut unresolved_sab: Vec<usize> = Vec::new();
    for t in ctx.record_ids(RecordKindV1::Team) {
        if !team_in_cn_league(ctx, t) {
            continue;
        }
        if let Some(c) = seat_canon_base(ctx, t) {
            present.insert(c);
        } else if team_in_sab_league(ctx, t) && !raw_holders.contains(&t) {
            unresolved_sab.push(t);
        }
    }
    if unresolved_sab.len() != 1 || unresolved_sab[0] != tid {
        return None;
    }
    let missing_real: Vec<&'static str> = KPL_LOGO_NAMES
        .iter()
        .map(|&(_, n)| n)
        .filter(|&n| is_real_kpl(n) && !present.contains(n))
        .collect();
    if missing_real.len() == 1 {
        return Some(missing_real[0].to_string());
    }
    if missing_real.is_empty() {
        let missing_filler: Vec<&'static str> = FILLER_TEAM_NAMES
            .iter()
            .copied()
            .filter(|&n| !present.contains(n))
            .collect();
        if missing_filler.len() == 1 {
            return Some(missing_filler[0].to_string());
        }
    }
    None
}

/// 开档 / 读档 / 换季时持久化 CN 席位锚点（`kpl_seat_canon_map`）与初始临时席位（`temp_seat_holder`）。
///
/// 只要首帧能识别出 18 真队 + 12 挂名（含大厅已改名/换徽经主场或唯一缺口认回者），立刻将其 `tid -> 标准名`
/// 写入存档，之后局内通过 `ChangeTeamName` / `ChangeTeamLogo` 随意修改队名与自定义图片队徽都不会丢失身份。
/// 未安装 `kpl_real` 的原版存档直接返回，绝不污染原版。
pub(crate) fn sync_seat_anchors(ctx: &mut StableServerCtx<'_>) {
    if !has_kpl_real_signals(ctx) {
        return;
    }
    let mut cn_ids: Vec<usize> = ctx
        .record_ids(RecordKindV1::Team)
        .into_iter()
        .filter(|&t| team_in_cn_league(ctx, t))
        .collect();
    cn_ids.sort_unstable();
    let cn_set: HashSet<usize> = cn_ids.iter().copied().collect();

    let mut map: HashMap<usize, String> = seat_canon_anchor_map(ctx)
        .into_iter()
        .filter(|(tid, _)| cn_set.contains(tid))
        .collect();
    let mut used_canons: HashSet<String> = map.values().cloned().collect();

    for &tid in &cn_ids {
        if map.contains_key(&tid) {
            continue;
        }
        if let Some(canon) = seat_canonical_name(ctx, tid) {
            if !used_canons.contains(&canon) {
                used_canons.insert(canon.clone());
                map.insert(tid, canon);
            }
        }
    }

    if !map.is_empty() {
        let formatted = format_seat_canon_map(&map);
        if ctx.save_get_string(SEAT_CANON_MAP_KEY).as_deref() != Some(formatted.as_str()) {
            ctx.save_set_string(SEAT_CANON_MAP_KEY, &formatted);
            let mut tc = lock_tick();
            tc.seat_canon_map = Some(map);
            tc.real_teams = None;
            tc.temp_holder_cache = None;
        }
    }

    // 初始临时席位（桐乡情久 / 深圳KLG）同样尽早落盘，防止之后局内改名+换徽丢失默认归属。
    let cur_holders: Vec<usize> = ctx
        .save_get_string(TEMP_SEAT_KEY)
        .map(|s| {
            s.split(',')
                .filter_map(|x| x.trim().parse::<usize>().ok())
                .filter(|id| cn_set.contains(id))
                .collect()
        })
        .unwrap_or_default();
    if cur_holders.len() != SEAT_MATCHES {
        let resolved = temp_holders(ctx);
        if resolved.len() == SEAT_MATCHES {
            let holder_str = resolved
                .iter()
                .map(|x| x.to_string())
                .collect::<Vec<_>>()
                .join(",");
            ctx.save_set_string(TEMP_SEAT_KEY, &holder_str);
            let mut tc = lock_tick();
            tc.temp_holder_cache = Some(resolved);
            tc.real_teams = None;
        }
    }
}

/// 认出的标准名（白名单认不出时退回现用队名）——给「改名后仍要按 roster 匹配」的地方用。
pub(crate) fn canonical_team_name(ctx: &StableServerCtx<'_>, tid: usize) -> String {
    seat_canonical_name(ctx, tid).unwrap_or_else(|| team_name(ctx, tid))
}

/// 临时席位持有者（2 个 team id，有序）。
/// 存档键缺省时 = CN 联赛里标准名为 桐乡情久 / 深圳KLG 的两队（按 team id 升序）。
pub(crate) fn temp_holders(ctx: &StableServerCtx<'_>) -> Vec<usize> {
    if let Some(v) = lock_tick().temp_holder_cache.clone() {
        return v;
    }
    let mut v: Vec<usize> = ctx
        .save_get_string(TEMP_SEAT_KEY)
        .map(|s| {
            s.split(',')
                .filter_map(|x| x.trim().parse::<usize>().ok())
                .collect()
        })
        .unwrap_or_default();
    if v.len() != 2 {
        let mut def: Vec<usize> = ctx
            .record_ids(RecordKindV1::Team)
            .into_iter()
            .filter(|&t| {
                team_in_cn_league(ctx, t)
                    && seat_canonical_name(ctx, t)
                        .map(|n| INITIAL_TEMP_NAMES.contains(&n.as_str()))
                        .unwrap_or(false)
            })
            .collect();
        def.sort_unstable();
        v = if def.len() == 2 { def } else { Vec::new() };
    }
    lock_tick().temp_holder_cache = Some(v.clone());
    v
}

/// 玩家自建队（仅当它在 CN 联赛内才算；其它联赛的自建队走原逻辑，不在这里）。
pub(crate) fn player_cn_team(ctx: &StableServerCtx<'_>) -> Option<usize> {
    if let Some(v) = lock_tick().player_team {
        return v;
    }
    let v = ctx
        .player_team_id(0)
        .filter(|&t| team_in_cn_league(ctx, t));
    lock_tick().player_team = Some(v);
    v
}

/// 席位分类（见顶部说明）。纯读，靠 TickCache 摊薄。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Seat {
    /// 16 个固定席位真队。
    Fixed16,
    /// 临时席位持有队（每季席位赛保席；由 `temp_seat_holder` 决定）。
    TempSeat,
    /// 12 个挂名空壳队。
    Filler12,
    /// CN 联赛里的玩家自建队（默认在 K甲；赢席位赛期间算 TempSeat）。
    PlayerTeam,
    /// 其余（K甲 青训/它队，以及所有其它联赛的队伍——含其它联赛的自建队）。
    Other,
}

pub(crate) fn seat_is_real(s: Seat) -> bool {
    matches!(s, Seat::Fixed16 | Seat::TempSeat)
}

pub(crate) fn seat_of(ctx: &StableServerCtx<'_>, t: usize) -> Seat {
    let cn = team_in_cn_league(ctx, t);
    if !cn {
        // 明确归属其它联赛（region 0/2/3/4）的一律返回 Seat::Other，避免外赛区自建队撞名误入 CN。
        if team_league(ctx, t)
            .and_then(|lid| league_region(ctx, lid))
            .is_some()
        {
            return Seat::Other;
        }
        // 无联赛元数据（精简单测夹具）：保持旧的名字白名单语义。
        let name = team_name(ctx, t);
        if is_real_kpl(&name) {
            return Seat::Fixed16;
        }
        if is_filler_team(&name) {
            return Seat::Filler12;
        }
        return Seat::Other;
    }
    if temp_holders(ctx).contains(&t) {
        return Seat::TempSeat;
    }
    if let Some(c) = seat_canonical_name(ctx, t) {
        if is_real_kpl(&c) {
            // 初始临时席位队（情久/KLG）丢了席位 ⇒ 回到 K甲，不再算席位队。
            return if INITIAL_TEMP_NAMES.contains(&c.as_str()) {
                Seat::Other
            } else {
                Seat::Fixed16
            };
        }
        if is_filler_team(&c) {
            return Seat::Filler12;
        }
    }
    if player_cn_team(ctx) == Some(t) {
        return Seat::PlayerTeam;
    }
    Seat::Other
}


// ======================= 席位赛（K甲前 2 vs 临时席位持有者） =======================
//
// 2026-12-16 用户拍板：
//   - K甲前 2 名各打一个临时席位持有者（初始 桐乡情久 / 深圳KLG），2 场 BO7；
//   - 胜者上位、成为新的临时席位持有者（「就算升上去了也是临时席位，无论联赛
//     排名都要参与后续席位赛」）；败者下 K甲；一对一换位，席位永不空；
//   - 「不是进 B 组」：第一轮仍是 18 支席位队随机抽签分一组/二组/三组，席位赛
//     只决定两个临时席位归谁，分组由下一季开赛抽签决定（`maybe_draw_groups`）；
//   - 引擎原生 B↔K甲 升降级已由 `enforce_same_tier`（TACJ2 也压 div0）+
//     `cancel_stale_promotion` 关掉，进 KPL 只能走本函数；
//   - 只在 CN 联赛（region 1/5）生效，其它联赛的自建队一律不碰。
//
// 机制沿用资格赛/卡位赛/突围赛那套已被实测证明能「凭空多打几场」的做法：
// 从 2099 孤儿池借 2 场 Match，改 team1/team2 + need_win=4(BO7) + date 到季后赛
// 最晚日的次日；**不追加进任何容器**（引擎按 Match.date 触发）。打完读
// running_state.End 的 winner → swap Team.league_id + 写 temp_seat_holder →
// 把 2 场推回 2099 释放。
//
// 触发：S/A/B 常规赛 45×3 全打完 + 最近一届 16 场季后赛全打完 + K甲 45 场打完。
// 这同时覆盖 Spring 和 Summer 两个赛季（每个赛季末各一次：Spring 末决定夏季席位，
// Summer 末决定下一年春季席位）。
pub(crate) const SEAT_TOURNAMENT: bool = true;
pub(crate) const SEAT_MATCHES: usize = 2;
pub(crate) const SEAT_NEED_WIN: i64 = 4; // BO7
pub(crate) const SEAT_SLOT_PREFIX: &str = "seat_";

/// 存档里**已经布置过**席位赛的赛季 tag（按 setup 键反查）。
pub(crate) fn existing_seat_tags(ctx: &StableServerCtx<'_>) -> Vec<usize> {
    let prefix = format!("{SEAT_SLOT_PREFIX}setup_");
    let mut v: Vec<usize> = ctx
        .save_keys()
        .iter()
        .filter_map(|k| k.strip_prefix(&prefix))
        .filter_map(|s| s.parse::<usize>().ok())
        .collect();
    v.sort_unstable();
    v.dedup();
    v
}

/// 解析席位赛对阵串 `"a,b;c,d"` → `[(a,b),(c,d)]`。
pub(crate) fn parse_seat_pairs(raw: &str) -> Vec<(usize, usize)> {
    raw.split(';')
        .filter_map(|p| {
            let mut it = p.split(',');
            Some((
                it.next()?.trim().parse::<usize>().ok()?,
                it.next()?.trim().parse::<usize>().ok()?,
            ))
        })
        .collect()
}

/// 席位赛结果 → (新持有者列表, 换队列表)。**纯函数**，便于单测。
///
/// `pairs[i] = (K甲挑战者, 席位持有者)`；`winners[i]` = 第 i 场胜者；
/// `holder_lids[i]` = 该持有者原来所在联赛（S/A/B）的 League id。
/// 返回 `(new_holders, swaps)`，`swaps` = `[(晋升队, 降级队, 原持有者联赛 id)]`。
/// 任何一场胜者不是对阵双方之一 ⇒ `None`（不信任异常数据，不动任何东西）。
/// 席位永不空：`new_holders.len() == SEAT_MATCHES`，败者一对一去 K甲。
pub(crate) fn seat_outcome(
    pairs: &[(usize, usize)],
    winners: &[usize],
    holder_lids: &[usize],
) -> Option<(Vec<usize>, Vec<(usize, usize, usize)>)> {
    if pairs.len() != SEAT_MATCHES
        || winners.len() != SEAT_MATCHES
        || holder_lids.len() != SEAT_MATCHES
    {
        return None;
    }
    let mut new_holders = Vec::with_capacity(SEAT_MATCHES);
    let mut swaps = Vec::new();
    for i in 0..SEAT_MATCHES {
        let (chal, hold) = pairs[i];
        let w = winners[i];
        if w == chal {
            new_holders.push(chal);
            swaps.push((chal, hold, holder_lids[i]));
        } else if w == hold {
            new_holders.push(hold);
        } else {
            return None;
        }
    }
    Some((new_holders, swaps))
}

/// 所有「`po_sids_{tag}` / `po_aids_{tag}` 都存在」的赛季 tag。
pub(crate) fn seat_po_tags(ctx: &StableServerCtx<'_>) -> Vec<usize> {
    let prefix = "po_sids_";
    let mut v: Vec<usize> = ctx
        .save_keys()
        .iter()
        .filter_map(|k| k.strip_prefix(prefix))
        .filter_map(|s| s.parse::<usize>().ok())
        .collect();
    v.sort_unstable();
    v.dedup();
    v
}

/// 某赛季的 16 场季后赛 match id（与 `maybe_playoffs` 同一口径：S/A 交错）。
pub(crate) fn seat_po_mids(ctx: &StableServerCtx<'_>, tag: usize) -> Option<Vec<usize>> {
    let s = save_id_list(ctx, &format!("po_sids_{}", tag))?;
    let a = save_id_list(ctx, &format!("po_aids_{}", tag))?;
    if s.len() < 8 || a.len() < 8 {
        return None;
    }
    let mut v = Vec::with_capacity(16);
    for k in 0..8 {
        v.push(s[k]);
        v.push(a[k]);
    }
    Some(v)
}

/// 最近一届「16 场季后赛全打完」的赛季 tag、季后赛末日、以及那届的 S/A 容器。
///
/// 不用 `s_mids[0]` 当赛季标识：容器重建 / Match id 被复用时它会变，旧档里还残留
/// 着更早一届未 finalize 的 S 容器（实测 cid1 Spring 2026 finalized=false，而
/// 实际在打的是 Summer cid13/17/19）。用日期最新的那届季后赛反查更稳。
/// 返回的 `s_cid`/`a_cid` 供「所有主联赛夏季总决赛打完」判据使用（见
/// `seat_season_tail_finished`）。
pub(crate) fn seat_latest_finished_tag(ctx: &StableServerCtx<'_>) -> Option<(usize, String, Option<usize>, Option<usize>)> {
    let mut best: Option<(usize, String)> = None;
    for tag in seat_po_tags(ctx) {
        let Some(po) = seat_po_mids(ctx, tag) else {
            continue;
        };
        if !playoff_all_played(ctx, &po) {
            continue;
        }
        let last = po
            .iter()
            .map(|&m| match_date(ctx, m))
            .filter_map(|d| {
                let day = d.get(..10)?;
                (!day.starts_with("2099")).then(|| day.to_string())
            })
            .max()
            .unwrap_or_default();
        let take = match &best {
            None => true,
            Some((bt, bd)) => last > *bd || (last == *bd && tag > *bt),
        };
        if take {
            best = Some((tag, last));
        }
    }
    let (tag, last) = best?;
    // 该 tag 属于哪个 S/A 容器：哪一届 S 容器的首场 id（或 playoff 槽首场）等于 tag。
    let mut s_cid: Option<usize> = None;
    let mut a_cid: Option<usize> = None;
    for cid in ctx.record_ids(RecordKindV1::LeagueCompetition) {
        let Some(mids) = comp_mids(ctx, cid) else { continue };
        if mids.first() == Some(&tag) || mids.iter().take(45).any(|&m| m == tag) {
            match comp_league_name(ctx, cid).as_deref() {
                Some("TACC") => s_cid = Some(cid),
                Some("TACC2") => a_cid = Some(cid),
                _ => {}
            }
        }
    }
    Some((tag, last, s_cid, a_cid))
}

/// 「本季所有主联赛夏季总决赛打完」判据（与资格赛同一口径，防止席位赛在
/// 年总/挑战者杯还在进行时被排进赛季末空档）。
/// 只对 Summer 返回 true；春季（没有夏季总决赛）由 `seat_latest_finished_tag`
/// 的 16 场季后赛全打完单独判定即可。
pub(crate) fn seat_all_summer_finals_done(ctx: &StableServerCtx<'_>) -> bool {
    summer_finals_all_done(ctx)
}

/// 当前赛季的 K甲(TACJ2) 容器。`sab_comps_live` 不覆盖 TACJ2，这里用同一套活体
/// 识别：容器 standings 里多数球队的 `Team.league_id` 指向 TACJ2 ⇒ 它是 K甲 容器；
/// 按 (未 finalize 未打完 → 未 finalize 已打完 → 已 finalize) 优先、同档取 cid 最大。
/// 活体识别不到时退回到 `League.competitions` 反查（含已 finalize）取 cid 最大。
pub(crate) fn seat_kgl_comp(ctx: &StableServerCtx<'_>) -> Option<usize> {
    let kgl_lid = league_id_by_name(ctx, "TACJ2")?;
    let mut best: Option<(usize, u8)> = None;
    for cid in ctx.record_ids(RecordKindV1::LeagueCompetition) {
        let Some(mids) = comp_mids(ctx, cid) else {
            continue;
        };
        if mids.len() < 45 {
            continue;
        }
        let Some(json) = ctx.record_get_json(RecordKindV1::LeagueCompetition, cid, "standings")
        else {
            continue;
        };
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
        if total == 0 || votes * 2 <= total {
            continue;
        }
        let kgl_done = !mids.is_empty() && mids.iter().all(|&m| is_played(ctx, m));
        let rank: u8 = match (is_finalized(ctx, cid), kgl_done) {
            (false, false) => 0,
            (false, true) => 1,
            (true, _) => 2,
        };
        let better = match best {
            None => true,
            Some((old, old_rank)) => rank < old_rank || (rank == old_rank && cid > old),
        };
        if better {
            best = Some((cid, rank));
        }
    }
    if let Some((cid, _)) = best {
        return Some(cid);
    }
    let mut cands = cn_d1_comps(ctx, false);
    cands.extend(cn_d1_comps(ctx, true));
    cands
        .into_iter()
        .filter(|&cid| comp_league_name(ctx, cid).as_deref() == Some("TACJ2"))
        .max()
}

/// K甲 积分榜里真正在 K甲 的队（按战绩排名，排除 S/A/B 席位队与挂名队）。
pub(crate) fn seat_kgl_ranked(ctx: &StableServerCtx<'_>, kgl_cid: usize, kgl_lid: usize) -> Vec<usize> {
    standings_ranked(ctx, kgl_cid)
        .into_iter()
        .map(|r| r.team)
        .filter(|&t| {
            let s = seat_of(ctx, t);
            team_league(ctx, t) == Some(kgl_lid) && !seat_is_real(s) && s != Seat::Filler12
        })
        .collect()
}

/// 席位赛新闻收件人：全体席位真队（含新持有者）+ K甲 全体。
pub(crate) fn seat_recipients(ctx: &StableServerCtx<'_>, kgl_lid: usize) -> Vec<usize> {
    let mut v = all_real_kpl_team_ids(ctx);
    for t in ctx.record_ids(RecordKindV1::Team) {
        if team_league(ctx, t) == Some(kgl_lid) {
            v.push(t);
        }
    }
    v.sort_unstable();
    v.dedup();
    v
}

/// 把**不是本赛季**的席位赛残留还回 2099 孤儿区并删掉其存档键。
///
/// 为什么必须做：席位赛的 Match 不挂任何容器，只靠 `Match.date` 触发；若赛季滚动
/// 后还留着过去日期的席位赛，引擎会把它当「欠赛」重放。另有一个坑：Match id 会
/// 被新赛季复用，所以只有「队仍是我们的对阵」时才敢改它的日期。
pub(crate) fn release_stale_seat_tags(ctx: &mut StableServerCtx<'_>, current: Option<usize>) -> String {
    let mut log = String::new();
    for tag in existing_seat_tags(ctx) {
        if Some(tag) == current {
            continue;
        }
        let mids = save_id_list(ctx, &format!("{SEAT_SLOT_PREFIX}mids_{}", tag)).unwrap_or_default();
        let pairs = parse_seat_pairs(
            &ctx.save_get_string(&format!("{SEAT_SLOT_PREFIX}pairs_{}", tag))
                .unwrap_or_default(),
        );
        let mut freed = 0usize;
        let mut played = 0usize;
        let mut skipped = 0usize;
        for (i, &mid) in mids.iter().enumerate() {
            if is_played(ctx, mid) || match_has_any_set(ctx, mid) {
                played += 1;
                continue;
            }
            let pair_ok = pairs.get(i).map_or(false, |&(a, b)| {
                match_team(ctx, mid, "team1") == Some(a) && match_team(ctx, mid, "team2") == Some(b)
            });
            if !pair_ok {
                skipped += 1;
                continue;
            }
            let d = match_date(ctx, mid);
            if !d.starts_with("2099") {
                park_unplayed_match(ctx, mid);
                freed += 1;
            }
        }
        for k in ["setup", "mids", "pairs", "day"] {
            ctx.save_remove_key(&format!("{SEAT_SLOT_PREFIX}{k}_{}", tag));
        }
        log.push_str(&format!(
            "drop tag={tag} freed={freed} played={played} skipped={skipped}; "
        ));
    }
    log
}

/// 有残留才清（热路径早退时用：`save_keys` 本身很便宜，`apply_breaker_picks` 每 tick
/// 也在扫）。
pub(crate) fn release_stale_seat_tags_if_any(ctx: &mut StableServerCtx<'_>, current: Option<usize>) {
    if existing_seat_tags(ctx).is_empty() {
        return;
    }
    let log = release_stale_seat_tags(ctx, current);
    if !log.is_empty() {
        ctx.save_set_string("kpl_diag_seat_stale", log.trim());
    }
}

/// 纯逻辑：判断本季资格赛/年总是否已经推进到无法安全插入席位赛的阶段。
///
/// - 资格赛已定稿（`qual_final_`）/年总已写队（`final16_`）或资格赛已开打任意一场 ⇒ 必须跳过；
/// - 资格赛仅布置但一场未打（例如夏季总决赛刚完即预排了 6 天后的资格赛，而 K甲 晚一天完赛）：
///   只要算出的席位赛日期严格早于资格赛开赛日（`seat_day < qual_day`），仍可安全安排在 6 天空档内；
/// - 若存在 `qual_setup_` 但缺 `qual_day_`（旧档/异常键）或 `seat_day >= qual_day`，跳过防止撞期或过去日期重放。
pub(crate) fn seat_blocked_by_qual(
    qual_final_or_f16: bool,
    qual_setup: bool,
    any_qual_played: bool,
    qual_day: Option<&str>,
    seat_day: &str,
) -> bool {
    if qual_final_or_f16 || any_qual_played {
        return true;
    }
    if !qual_setup {
        return false;
    }
    match qual_day.and_then(|d| d.get(..10)) {
        Some(qd) => seat_day >= qd,
        None => true,
    }
}

/// 纯逻辑：汇总席位赛的基准最晚日（CN 常规赛 + 季后赛 + K甲季后赛 + 夏季各主赛区总决赛），
/// 返回席位赛应排定的次日 `YYYY-MM-DD`。
pub(crate) fn seat_schedule_day(
    cn_latest: &str,
    kgl_po_latest: Option<&str>,
    summer_final: Option<&str>,
) -> Option<String> {
    let mut latest = cn_latest.get(..10).unwrap_or("").to_string();
    for cand in [kgl_po_latest, summer_final].into_iter().flatten() {
        if let Some(d) = cand.get(..10) {
            if !d.starts_with("2099") && d > latest.as_str() {
                latest = d.to_string();
            }
        }
    }
    if latest.is_empty() {
        return None;
    }
    Some(shift_day(&latest, 1))
}

/// 每季赛季末的席位赛主流程（Spring 结束、Summer 结束各一次）。
///
/// 触发：S/A/B 常规赛 45×3 全打完 + 最近一届 16 场季后赛全打完 + K甲 45 场打完。
/// 布置：K甲积分榜前 2（两名 K甲 队）vs `temp_holders(ctx)`（2 个临时席位持有者），
/// 一对一 2 场 BO7，借 2099 孤儿池 Match，日期排在季后赛最晚日次日（当晚 19:00/20:30）。
/// 结算：胜者成为新临时席位持有者；K甲 队赢 ⇒ 与败者互换 `Team.league_id`
///      （胜者进 S/A/B，败者进 K甲，席位一对一永不为空）；写 `temp_seat_holder`，
///      清席位相关缓存，把 2 场推回 2099 释放，推新闻，落 `seat_done_{tag}`。
/// 幂等：`seat_setup_{tag}` / `seat_done_{tag}` 存档键；跨读档不重排不重算。
pub(crate) fn maybe_seat_tournament(ctx: &mut StableServerCtx<'_>) {
    if !SEAT_TOURNAMENT {
        return;
    }
    let Some(c) = sab_comps(ctx).or_else(|| sab_comps_all(ctx)) else {
        release_stale_seat_tags_if_any(ctx, None);
        return;
    };
    let (Some(s_mids), Some(a_mids), Some(b_mids)) =
        (comp_mids(ctx, c.s), comp_mids(ctx, c.a), comp_mids(ctx, c.b))
    else {
        return;
    };
    // ① 常规赛没打完 ⇒ 还不到席位赛的时候（热路径就在这第一行返回）。
    if !(season_over(ctx, &s_mids) && season_over(ctx, &a_mids) && season_over(ctx, &b_mids)) {
        release_stale_seat_tags_if_any(ctx, None);
        return;
    }
    // ② 本季 = 最近一届「16 场季后赛全打完」的赛季。
    let Some((tag, po_last, _s_cid, _a_cid)) = seat_latest_finished_tag(ctx) else {
        release_stale_seat_tags_if_any(ctx, None);
        return;
    };
    let done_key = format!("{SEAT_SLOT_PREFIX}done_{}", tag);
    if ctx.save_get_string(&done_key).is_some() {
        release_stale_seat_tags_if_any(ctx, Some(tag));
        return;
    }
    let setup_key = format!("{SEAT_SLOT_PREFIX}setup_{}", tag);
    let Some(kgl_lid) = league_id_by_name(ctx, "TACJ2") else {
        return;
    };
    let Some(kgl_cid) = seat_kgl_comp(ctx) else {
        ctx.save_set_string("kpl_diag_seat", &format!("tag={tag} 找不到 K甲 容器"));
        return;
    };
    let Some(kgl_mids) = comp_mids(ctx, kgl_cid) else {
        return;
    };
    let kgl_total = kgl_mids.len();
    if kgl_total == 0 || kgl_mids.iter().any(|&m| !is_played(ctx, m)) {
        let played = kgl_mids.iter().filter(|&&m| is_played(ctx, m)).count();
        ctx.save_set_string(
            "kpl_diag_seat",
            &format!("tag={tag} 等 K甲 常规赛打完 ({played}/{kgl_total}, cid={kgl_cid})"),
        );
        return;
    }
    let kgl_po = comp_playoff_ids(ctx, kgl_cid).unwrap_or_default();
    if kgl_po
        .iter()
        .any(|&m| !match_date(ctx, m).starts_with("2099") && !is_played(ctx, m))
    {
        ctx.save_set_string(
            "kpl_diag_seat",
            &format!("tag={tag} 等 K甲 季后赛打完 (cid={kgl_cid})"),
        );
        return;
    }
    // ③ Summer 季末：等所有主联赛的夏季总决赛也打完（与资格赛同口径，防止
    //    席位赛被排进年总/挑战者杯日期窗口里）。
    //    Spring 季末没有夏季总决赛概念 —— 资格赛/年总都还没开始。用赛季容器
    //    `league_type` 区分：Spring 直接放行；Summer 必须 `summer_finals_all_done`。
    let season_type: String = [c.s, c.a, c.b]
        .iter()
        .find_map(|&cid| {
            ctx.record_get_string(RecordKindV1::LeagueCompetition, cid, "league_type")
        })
        .unwrap_or_default();
    let is_summer = season_type.to_lowercase().contains("summer");
    if is_summer && !seat_all_summer_finals_done(ctx) {
        ctx.save_set_string(
            "kpl_diag_seat",
            &format!("tag={tag} 等各赛区夏季总决赛打完 season={season_type}"),
        );
        return;
    }

    if ctx.save_get_string(&setup_key).is_none() {
        // ---- 布置 ----
        // 先算日期：本季所有已排比赛（CN 常规 45×3 + KPL 季后赛 16 + K甲 常规/季后赛 +
        // 夏季各主联赛总决赛最晚日）的次日。
        // 必须纳入 `summer_final_day`（夏季各赛区总决赛末日）与 K甲 季后赛末日，否则外赛区
        // 夏季总决赛晚于 CN 结束时，只按 CN 日期算出的席位赛会落到过去日期，同时夏季总决赛后
        // `SeasonTail` 预留了 6 天空档（`TAIL_GAP_AFTER_SUMMER = 6`），次日正好稳落空档内。
        let mut cn_latest = String::new();
        for v in [&s_mids, &a_mids, &b_mids] {
            for &m in v.iter().take(45) {
                let d = match_date(ctx, m);
                if let Some(day) = d.get(..10) {
                    if !day.starts_with("2099") && day > cn_latest.as_str() {
                        cn_latest = day.to_string();
                    }
                }
            }
        }
        for &m in &kgl_mids {
            let d = match_date(ctx, m);
            if let Some(day) = d.get(..10) {
                if !day.starts_with("2099") && day > cn_latest.as_str() {
                    cn_latest = day.to_string();
                }
            }
        }
        if let Some(po) = seat_po_mids(ctx, tag) {
            for m in po {
                let d = match_date(ctx, m);
                if let Some(day) = d.get(..10) {
                    if !day.starts_with("2099") && day > cn_latest.as_str() {
                        cn_latest = day.to_string();
                    }
                }
            }
        }
        let kgl_po_latest = kgl_po
            .iter()
            .map(|&m| match_date(ctx, m))
            .filter_map(|d| {
                let day = d.get(..10)?;
                (!day.starts_with("2099")).then(|| day.to_string())
            })
            .max();
        let sf_day = if is_summer {
            summer_final_day(ctx)
        } else {
            None
        };
        let Some(day) = seat_schedule_day(&cn_latest, kgl_po_latest.as_deref(), sf_day.as_deref())
        else {
            ctx.save_set_string(
                "kpl_diag_seat",
                &format!("tag={tag} 读不到日期 latest={cn_latest:?}"),
            );
            return;
        };
        if po_last.is_empty() {
            ctx.save_set_string(
                "kpl_diag_seat",
                &format!("tag={tag} 读不到季后赛末日 po_last={po_last:?}"),
            );
            return;
        }
        // 旧存档加载新版本 / 本季资格赛已经开打或无空档 ⇒ 不补排席位赛，防撞期或过去日期重放。
        let qual_final_or_f16 = ["qual_final_", "final16_"]
            .iter()
            .any(|p| ctx.save_get_string(&format!("{p}{}", tag)).is_some());
        let qual_setup = ctx
            .save_get_string(&format!("{QUAL_SLOT_PREFIX}setup_{}", tag))
            .is_some();
        let any_qual_played = save_id_list(ctx, &format!("{QUAL_SLOT_PREFIX}mids_{}", tag))
            .unwrap_or_default()
            .iter()
            .any(|&m| is_played(ctx, m));
        let qual_day = ctx.save_get_string(&format!("{QUAL_SLOT_PREFIX}day_{}", tag));
        if seat_blocked_by_qual(
            qual_final_or_f16,
            qual_setup,
            any_qual_played,
            qual_day.as_deref(),
            &day,
        ) {
            ctx.save_set_string(&done_key, "skip");
            ctx.save_set_string(
                "kpl_diag_seat",
                &format!(
                    "tag={tag} skip 本季资格赛/年总已推进 seat_day={day} qual_day={qual_day:?}"
                ),
            );
            return;
        }
        let holders = temp_holders(ctx);
        if holders.len() != SEAT_MATCHES {
            ctx.save_set_string(
                "kpl_diag_seat",
                &format!("tag={tag} 持有者异常 holders={holders:?}"),
            );
            return;
        }
        let sab_lids: Vec<usize> = ["TACC", "TACC2", "TACJ"]
            .iter()
            .filter_map(|n| league_id_by_name(ctx, n))
            .collect();
        let holder_lids: Vec<usize> = holders
            .iter()
            .map(|&h| team_league(ctx, h).unwrap_or(usize::MAX))
            .collect();
        if holder_lids.iter().any(|l| !sab_lids.contains(l)) {
            ctx.save_set_string(
                "kpl_diag_seat",
                &format!("tag={tag} 持有者不在 S/A/B holders={holders:?} lids={holder_lids:?}"),
            );
            return;
        }
        let kgl_rank = seat_kgl_ranked(ctx, kgl_cid, kgl_lid);
        if kgl_rank.len() < SEAT_MATCHES {
            ctx.save_set_string(
                "kpl_diag_seat",
                &format!("tag={tag} K甲 排名不足 len={}", kgl_rank.len()),
            );
            return;
        }
        let pairs: Vec<(usize, usize)> = (0..SEAT_MATCHES)
            .map(|i| (kgl_rank[i], holders[i]))
            .collect();
        if pairs[0].0 == pairs[1].0 || holders.iter().any(|h| pairs.iter().any(|p| p.0 == *h)) {
            ctx.save_set_string(
                "kpl_diag_seat",
                &format!("tag={tag} 对阵重复 pairs={pairs:?}"),
            );
            return;
        }
        let mids = find_orphan_matches(ctx, SEAT_MATCHES);
        if mids.len() != SEAT_MATCHES {
            ctx.save_set_string(
                "kpl_diag_seat",
                &format!("tag={tag} 孤儿不够 {}/{}", mids.len(), SEAT_MATCHES),
            );
            return;
        }
        for (i, &(x, y)) in pairs.iter().enumerate() {
            let mid = mids[i];
            // 2 场同日错开时刻（同一支队只会打其中一场）。
            let date = qual_date_at(&day, 0, i);
            if !match_activate_custom(ctx, mid, x, y, SEAT_NEED_WIN, &date) {
                return;
            }
        }
        ctx.save_set_string(
            &format!("{SEAT_SLOT_PREFIX}mids_{}", tag),
            &mids
                .iter()
                .map(|x| x.to_string())
                .collect::<Vec<_>>()
                .join(","),
        );
        ctx.save_set_string(
            &format!("{SEAT_SLOT_PREFIX}pairs_{}", tag),
            &pairs
                .iter()
                .map(|(x, y)| format!("{},{}", x, y))
                .collect::<Vec<_>>()
                .join(";"),
        );
        ctx.save_set_string(&format!("{SEAT_SLOT_PREFIX}day_{}", tag), &day);
        ctx.save_set_string(&setup_key, "1");
        let mut content = format!("KPL 席位赛（BO7）已排定，{} 开打：\n", day);
        for (i, &(x, y)) in pairs.iter().enumerate() {
            content.push_str(&format!(
                "第 {} 场：K甲 {} vs 临时席位 {}\n",
                i + 1,
                team_name(ctx, x),
                team_name(ctx, y),
            ));
        }
        content.push_str("胜者获得下赛季临时席位（下季仍需保席），败者进入 K甲。\n");
        for tid in seat_recipients(ctx, kgl_lid) {
            ctx.news_push(tid, "KPL 席位赛对阵", &content, "KPL");
        }
        ctx.save_set_string(
            "kpl_diag_seat",
            &format!(
                "tag={tag} setup day={day} po_last={po_last} pairs={} holders={:?} kgl_cid={kgl_cid} mids={:?}",
                pairs
                    .iter()
                    .map(|(x, y)| format!("{x},{y}"))
                    .collect::<Vec<_>>()
                    .join(";"),
                holders,
                mids,
            ),
        );
        return;
    }

    // ---- 已布置：等 2 场打完再结算 ----
    let Some(mids) = save_id_list(ctx, &format!("{SEAT_SLOT_PREFIX}mids_{}", tag)) else {
        return;
    };
    let pairs = parse_seat_pairs(
        &ctx.save_get_string(&format!("{SEAT_SLOT_PREFIX}pairs_{}", tag))
            .unwrap_or_default(),
    );
    if mids.len() != SEAT_MATCHES || pairs.len() != SEAT_MATCHES {
        ctx.save_set_string(
            "kpl_diag_seat",
            &format!("tag={tag} 存档键损坏 mids={mids:?} pairs={pairs:?}"),
        );
        return;
    }
    let results: Vec<Option<(usize, i64, i64)>> =
        mids.iter().map(|&m| match_result(ctx, m)).collect();
    if results.iter().any(Option::is_none) {
        return;
    }
    let res: Vec<(usize, i64, i64)> = results.into_iter().flatten().collect();
    let winners: Vec<usize> = res.iter().map(|r| r.0).collect();
    let sab_lids: Vec<usize> = ["TACC", "TACC2", "TACJ"]
        .iter()
        .filter_map(|n| league_id_by_name(ctx, n))
        .collect();
    let holder_lids: Vec<usize> = pairs
        .iter()
        .map(|&(_, h)| team_league(ctx, h).unwrap_or(usize::MAX))
        .collect();
    if holder_lids.iter().any(|l| !sab_lids.contains(l)) {
        // 持有者已不在 S/A/B（异常存档）：不换队，只标记完成，防反复重算。
        // 注意：此时两场席位赛都已完赛，绝不能把 date 改回 2099-12-31（会永久污染战队聊天 squad_talk）。
        ctx.save_set_string(&done_key, "1");
        ctx.save_set_string(
            "kpl_diag_seat",
            &format!(
                "tag={tag} skip 持有者不在 S/A/B pairs={pairs:?} lids={holder_lids:?}"
            ),
        );
        return;
    }
    let Some((new_holders, swaps)) = seat_outcome(&pairs, &winners, &holder_lids) else {
        ctx.save_set_string(
            "kpl_diag_seat",
            &format!("tag={tag} 结果异常 winners={winners:?} pairs={pairs:?}"),
        );
        return;
    };
    for (chal, hold, hlid) in &swaps {
        rec_set_json(ctx, RecordKindV1::Team, *chal, "league_id", &hlid.to_string());
        rec_set_json(ctx, RecordKindV1::Team, *hold, "league_id", &kgl_lid.to_string());
    }
    let holder_str = new_holders
        .iter()
        .map(|x| x.to_string())
        .collect::<Vec<_>>()
        .join(",");
    ctx.save_set_string(TEMP_SEAT_KEY, &holder_str);
    // 换队后 Seat 判定会变：清掉受影响的缓存（temp_holder_cache / real_teams /
    // teams_by_league / filler_ids），否则本 tick 内其他函数还按旧席位算。
    cache_clear();
    {
        let mut p = lock_played();
        p.teams_by_league = None;
        p.filler_ids = None;
    }
    // 席位赛已完赛，保留真实历史比赛日期（与年总擂台赛/突围赛一致）：
    // 不能改回 2099-12-31，否则 `squad_talk` 无上界扫历史战绩时会把 2099 完赛记录永远当成昨天刚打完。
    // 新闻（结算后的席位归属）
    let mut content = String::from("KPL 席位赛结果：\n");
    for (i, &mid) in mids.iter().enumerate() {
        let (w, s1, s2) = res[i];
        let (x, y) = pairs[i];
        content.push_str(&format!(
            "第 {} 场：{} {}:{} {} → {} 胜\n",
            i + 1,
            team_name(ctx, x),
            s1,
            s2,
            team_name(ctx, y),
            team_name(ctx, w)
        ));
        let _ = mid;
    }
    content.push_str(&format!(
        "下赛季临时席位持有者：{}、{}\n",
        team_name(ctx, new_holders[0]),
        team_name(ctx, new_holders[1]),
    ));
    for tid in seat_recipients(ctx, kgl_lid) {
        ctx.news_push(tid, "KPL 席位赛结果", &content, "KPL");
    }
    ctx.save_set_string(&format!("{SEAT_SLOT_PREFIX}result_{}", tag), &holder_str);
    ctx.save_set_string(&done_key, "1");
    let seat_summary = if swaps.is_empty() {
        format!(
            "临时席位保级成功：{}、{}",
            team_name(ctx, new_holders[0]),
            team_name(ctx, new_holders[1]),
        )
    } else {
        let parts: Vec<String> = swaps
            .iter()
            .map(|(chall, holder, _)| format!("{} ↑ / {} ↓", team_name(ctx, *chall), team_name(ctx, *holder)))
            .collect();
        format!("席位更替：{}", parts.join("；"))
    };
    attach_seat_note_to_honor(ctx, tag, &seat_summary);
    let stale = release_stale_seat_tags(ctx, Some(tag));
    if !stale.is_empty() {
        ctx.save_set_string("kpl_diag_seat_stale", stale.trim());
    }
    ctx.save_set_string(
        "kpl_diag_seat",
        &format!(
            "tag={tag} done winners={holder_str} swaps={} pairs={}",
            swaps
                .iter()
                .map(|(c, h, l)| format!("{c}<-{h}:{l}"))
                .collect::<Vec<_>>()
                .join(";"),
            pairs
                .iter()
                .map(|(x, y)| format!("{x},{y}"))
                .collect::<Vec<_>>()
                .join(";"),
        ),
    );
}

