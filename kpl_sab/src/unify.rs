use crate::*;

// ============================ v2.4.0 KPL 三组大一统 & 零割裂核心 ============================
//
// 职责：
// 1. `unify_cn_region`：将 KPL S/A/B 三组（`TACC` / `TACC2` / `TACJ`）统一到 `region_id = 1, division = 0`
//    （「中国」），同时保留 K甲（`TACJ2`）独立守住 `region_id = 5, division = 0`（「K甲」），
//    经反汇编实锤 365 天零 panic（`0x1b7fd50 -> 0x1b80150` 与 `0x1b9cde0` 全年安全）且彻底废除
//    `maybe_fill_b_playoffs`；
// 2. `sync_cn_languages`：全服选手（含历史快照与训练经验）和职员的 `"1"` ↔ `"5"` 双向取 `max`
//    镜像（纯外援不白送中文），实现 KPL 与 K甲 零语言惩罚无缝转会/升降；
// 3. `sync_cn_soloranks`：旧档留在 `region 5` 的 KPL（原 B 组）选手单排分自动平滑继承到 `region 1`
//    国服天梯，合服不掉分；
// 4. `cleanup_historical_fake_ab_awards`：旧档启动一次清洗历史已完赛 A/B 组容器的 `playoffs`、
//    剔除 `Athlete.career_awards` 中的 `TACC2`/`TACJ` 假奖项，并补写历届缺失的 `FinalsMvp`；
// 5. `sync_kpl_cross_group_news`（方案 A）：严格白名单桥接 S 组权威季末/颁奖公告与全 CN 公开转会动态
//    至玩家收件箱（去重、限流、保留原生富文本卡片、严防私密邮件泄漏）；
// 6. `rewrite_kpl_practice_requests`：将玩家收件箱中来自 12 支挂名队的未回复训练赛邀约自动改写为
//    当天无赛程冲突的跨组真实 KPL 战队（无空档则移除），彻底消灭挂名队骚扰并打通 S/A/B 跨组训练赛。

const AB_CLEAN_KEY: &str = "kpl_v240_ab_clean_v1";
const NEWS_BRIDGE_INIT_KEY: &str = "kpl_news_bridge_init_v1";
const NEWS_BRIDGE_FPS_KEY: &str = "kpl_news_bridge_fps_v1";
const NEWS_BRIDGE_MAX_FPS: usize = 240;
const NEWS_BRIDGE_PER_TICK_CAP: usize = 8;

/// 把 `TACC`/`TACC2`/`TACJ` 全部统一到 `region_id = 1, division = 0`（中国 KPL 三组大一统），
/// `TACJ2`（K甲）保持 `region_id = 5, division = 0`（独立守住第 6 赛区槽位防国际种子计算崩溃）。
pub(crate) fn unify_cn_region(ctx: &mut StableServerCtx<'_>) {
    if lock_played().cn_region_unified {
        return;
    }

    for (name, want_reg) in [
        ("TACC", "1"),
        ("TACC2", "1"),
        ("TACJ", "1"),
        ("TACJ2", "5"),
    ] {
        let Some(lid) = league_id_by_name(ctx, name) else {
            continue;
        };
        let cur_reg = ctx
            .record_get_json(RecordKindV1::League, lid, "region_id")
            .unwrap_or_default();
        if cur_reg.trim() != want_reg {
            rec_set_json(ctx, RecordKindV1::League, lid, "region_id", want_reg);
        }
        let cur_div = ctx
            .record_get_json(RecordKindV1::League, lid, "division")
            .unwrap_or_default();
        if cur_div.trim() != "0" {
            rec_set_json(ctx, RecordKindV1::League, lid, "division", "0");
        }
    }
    lock_played().cn_region_unified = true;
}

// ============================ CN 语言双向镜像（"1" ↔ "5"） ============================

/// 纯函数：对单个语言 map JSON 对象（形如 `{"0":100,"1":60}`）做 `"1"` ↔ `"5"` 取 `max` 双向镜像。
/// - 若 `"1"` 与 `"5"` 都不存在或都 `<= 0`（纯外援），绝不改动，返回 `false`；
/// - 只要任一侧 `> 0`，将两侧同步为 `max(v1, v5)`，仅在发生实际变化时返回 `true`。
pub(crate) fn mirror_cn_lang_map_val(v: &mut JVal) -> bool {
    let JVal::Obj(entries) = v else {
        return false;
    };
    let v1 = entries
        .iter()
        .find(|(k, _)| k == "1")
        .and_then(|(_, val)| val.as_i64())
        .unwrap_or(0);
    let v5 = entries
        .iter()
        .find(|(k, _)| k == "5")
        .and_then(|(_, val)| val.as_i64())
        .unwrap_or(0);
    let m = v1.max(v5);
    if m <= 0 {
        return false;
    }
    let mut changed = false;
    for target in ["1", "5"] {
        if let Some((_, val)) = entries.iter_mut().find(|(k, _)| k == target) {
            if val.as_i64() != Some(m) {
                *val = JVal::Int(m);
                changed = true;
            }
        } else {
            entries.push((target.to_string(), JVal::Int(m)));
            changed = true;
        }
    }
    if changed {
        entries.sort_by(|a, b| {
            let ka = a.0.parse::<i64>().ok();
            let kb = b.0.parse::<i64>().ok();
            match (ka, kb) {
                (Some(x), Some(y)) => x.cmp(&y),
                _ => a.0.cmp(&b.0),
            }
        });
    }
    changed
}

/// 对 JSON 文本执行 `"1"` ↔ `"5"` 双向取 `max` 镜像；未发生变化时返回 `None`。
pub(crate) fn mirror_cn_lang_json(raw: &str) -> Option<String> {
    if !raw.contains("\"1\"") && !raw.contains("\"5\"") {
        return None;
    }
    let mut val = jval_parse(raw)?;
    if mirror_cn_lang_map_val(&mut val) {
        Some(jval_to_string(&val))
    } else {
        None
    }
}

/// 镜像全服选手（当前能力、历史周/月/年快照、初始快照、语言训练经验）与职员的 CN 语言熟练度（`"1"` ↔ `"5"`）。
/// 仅在 `on_server_start`、`SeasonRollover` 与 `TransferCompleted` 时调用，绝不进入每 tick 热路径。
pub(crate) fn sync_cn_languages(ctx: &mut StableServerCtx<'_>) {
    const ATH_LANG_PATHS: [&str; 6] = [
        "stat.language",
        "initial_stat.language",
        "prev_week_stat.language",
        "prev_month_stat.language",
        "prev_year_stat.language",
        "training_exp.language_by_region",
    ];
    for aid in ctx.record_ids(RecordKindV1::Athlete) {
        let Some(cur_stat) = ctx.record_get_json(RecordKindV1::Athlete, aid, "stat.language") else {
            continue;
        };
        let has_cn_stat = cur_stat.contains("\"1\"") || cur_stat.contains("\"5\"");
        if let Some(next) = mirror_cn_lang_json(&cur_stat) {
            ctx.record_set_json(RecordKindV1::Athlete, aid, "stat.language", &next);
        }
        let exp_raw = ctx.record_get_json(
            RecordKindV1::Athlete,
            aid,
            "training_exp.language_by_region",
        );
        let has_cn_exp = exp_raw
            .as_deref()
            .map_or(false, |s| s.contains("\"1\"") || s.contains("\"5\""));
        if let Some(ref raw) = exp_raw {
            if let Some(next) = mirror_cn_lang_json(raw) {
                ctx.record_set_json(
                    RecordKindV1::Athlete,
                    aid,
                    "training_exp.language_by_region",
                    &next,
                );
            }
        }
        // 纯外援（stat.language 与 training_exp 均不含 "1"/"5"）跳过其余 4 张历史快照，省 4 倍 FFI。
        if !has_cn_stat && !has_cn_exp {
            continue;
        }
        for path in &ATH_LANG_PATHS[1..5] {
            let Some(raw) = ctx.record_get_json(RecordKindV1::Athlete, aid, path) else {
                continue;
            };
            if let Some(next) = mirror_cn_lang_json(&raw) {
                ctx.record_set_json(RecordKindV1::Athlete, aid, path, &next);
            }
        }
    }

    // 职员语言：兼容 map（`{"1":100}`）与标量 region_id（`5`）两种格式。
    let kpl_lids: HashSet<usize> = ["TACC", "TACC2", "TACJ"]
        .iter()
        .filter_map(|n| league_id_by_name(ctx, n))
        .collect();
    for sid in ctx.record_ids(RecordKindV1::Staff) {
        let Some(raw) = ctx.record_get_json(RecordKindV1::Staff, sid, "language") else {
            continue;
        };
        let trimmed = raw.trim();
        if trimmed.starts_with('{') {
            if let Some(next) = mirror_cn_lang_json(trimmed) {
                ctx.record_set_json(RecordKindV1::Staff, sid, "language", &next);
            }
        } else if trimmed == "5" {
            let on_kpl = ctx
                .record_get_json(RecordKindV1::Staff, sid, "contract.InContract.team_id")
                .and_then(|s| s.trim().parse::<usize>().ok())
                .and_then(|tid| team_league(ctx, tid))
                .map_or(false, |lid| kpl_lids.contains(&lid));
            if on_kpl {
                ctx.record_set_json(RecordKindV1::Staff, sid, "language", "1");
            }
        }
    }
}

// ============================ 旧档单排合服继承（region 5 → region 1） ============================

fn jval_obj_set(entries: &mut Vec<(String, JVal)>, key: &str, val: JVal) {
    if let Some((_, slot)) = entries.iter_mut().find(|(k, _)| k == key) {
        *slot = val;
    } else {
        entries.push((key.to_string(), val));
    }
}

/// 纯函数：将选手 `soloranks` 数组中留在 `region_id = 5` 的高单排分/历史赛季平滑继承到 `region_id = 1`。
/// - 保留原 `region_id = 5` 条目（不毁历史），但把 `region_id = 1` 补齐或升级到两者更高分；
/// - 幂等：若已存在足够高的 `region_id = 1` 且无缺失历史赛季则返回 `None`。
pub(crate) fn merge_cn_soloranks_json(raw: &str) -> Option<String> {
    if !raw.contains("region_id") {
        return None;
    }
    let mut root = jval_parse(raw)?;
    let JVal::Arr(ref mut arr) = root else {
        return None;
    };
    let i5 = arr
        .iter()
        .position(|e| e.get("region_id").and_then(JVal::as_i64) == Some(5))?;
    let r5 = arr[i5].clone();
    let r5_rating = r5.get("rating").and_then(JVal::as_i64).unwrap_or(0);
    let r5_wins = r5.get("wins").and_then(JVal::as_i64).unwrap_or(0);
    let r5_losses = r5.get("losses").and_then(JVal::as_i64).unwrap_or(0);
    let r5_past: Vec<JVal> = r5
        .get("past_seasons")
        .and_then(JVal::as_arr)
        .map(|s| s.to_vec())
        .unwrap_or_default();

    let i1 = arr
        .iter()
        .position(|e| e.get("region_id").and_then(JVal::as_i64) == Some(1));

    match i1 {
        None => {
            let mut cloned = r5;
            if let JVal::Obj(ref mut entries) = cloned {
                jval_obj_set(entries, "region_id", JVal::Int(1));
                jval_obj_set(entries, "matches", JVal::Arr(Vec::new()));
            }
            arr.push(cloned);
            Some(jval_to_string(&root))
        }
        Some(idx1) => {
            let mut changed = false;
            if let JVal::Obj(ref mut entries) = arr[idx1] {
                let r1_rating = entries
                    .iter()
                    .find(|(k, _)| k == "rating")
                    .and_then(|(_, v)| v.as_i64())
                    .unwrap_or(0);
                let r1_wins = entries
                    .iter()
                    .find(|(k, _)| k == "wins")
                    .and_then(|(_, v)| v.as_i64())
                    .unwrap_or(0);
                let r1_losses = entries
                    .iter()
                    .find(|(k, _)| k == "losses")
                    .and_then(|(_, v)| v.as_i64())
                    .unwrap_or(0);
                if r5_rating > r1_rating {
                    jval_obj_set(entries, "rating", JVal::Int(r5_rating));
                    changed = true;
                }
                if r1_wins == 0 && r1_losses == 0 && (r5_wins > 0 || r5_losses > 0) {
                    jval_obj_set(entries, "wins", JVal::Int(r5_wins));
                    jval_obj_set(entries, "losses", JVal::Int(r5_losses));
                    changed = true;
                }
                if !r5_past.is_empty() {
                    let mut past = entries
                        .iter()
                        .find(|(k, _)| k == "past_seasons")
                        .and_then(|(_, v)| v.as_arr())
                        .map(|s| s.to_vec())
                        .unwrap_or_default();
                    let mut existing_years: HashSet<i64> = past
                        .iter()
                        .filter_map(|p| p.get("year").and_then(JVal::as_i64))
                        .collect();
                    let mut past_changed = false;
                    for p in &r5_past {
                        if let Some(y) = p.get("year").and_then(JVal::as_i64) {
                            if existing_years.insert(y) {
                                past.push(p.clone());
                                past_changed = true;
                            }
                        }
                    }
                    if past_changed {
                        past.sort_by_key(|p| p.get("year").and_then(JVal::as_i64).unwrap_or(0));
                        jval_obj_set(entries, "past_seasons", JVal::Arr(past));
                        changed = true;
                    }
                }
            }
            changed.then(|| jval_to_string(&root))
        }
    }
}

/// 将现役 KPL 战队（S/A/B 三组）中旧档留在 `region 5` 的选手单排分合服继承至 `region 1` 国服。
/// K甲（`TACJ2`）队员保持各自 `region 5` 天梯不动。
pub(crate) fn sync_cn_soloranks(ctx: &mut StableServerCtx<'_>) {
    let kpl_lids: HashSet<usize> = ["TACC", "TACC2", "TACJ"]
        .iter()
        .filter_map(|n| league_id_by_name(ctx, n))
        .collect();
    if kpl_lids.is_empty() {
        return;
    }
    let kpl_tids: HashSet<usize> = ctx
        .record_ids(RecordKindV1::Team)
        .into_iter()
        .filter(|&tid| team_league(ctx, tid).map_or(false, |l| kpl_lids.contains(&l)))
        .collect();
    if kpl_tids.is_empty() {
        return;
    }
    for aid in ctx.record_ids(RecordKindV1::Athlete) {
        let Some(tid) = ctx
            .record_get_json(RecordKindV1::Athlete, aid, "contract.InContract.team_id")
            .and_then(|s| s.trim().parse::<usize>().ok())
        else {
            continue;
        };
        if !kpl_tids.contains(&tid) {
            continue;
        }
        let Some(raw) = ctx.record_get_json(RecordKindV1::Athlete, aid, "soloranks") else {
            continue;
        };
        if let Some(next) = merge_cn_soloranks_json(&raw) {
            ctx.record_set_json(RecordKindV1::Athlete, aid, "soloranks", &next);
        }
    }
}

// ============================ 旧档历史假冠军 & career_awards 清洗 ============================

/// 纯函数：从 `Athlete.career_awards` JSON 数组中移除所有 `scope.League.league_id ∈ bad_lids` 的假奖项。
/// 仅在实际移除至少一条时返回 `Some(new_json)`。
pub(crate) fn strip_fake_league_awards_json(raw: &str, bad_lids: &[usize]) -> Option<String> {
    if bad_lids.is_empty() || raw.trim() == "[]" {
        return None;
    }
    let JVal::Arr(items) = jval_parse(raw)? else {
        return None;
    };
    let orig_len = items.len();
    let kept: Vec<JVal> = items
        .into_iter()
        .filter(|item| {
            let lid = item
                .get("scope")
                .and_then(|s| s.get("League"))
                .and_then(|l| l.get("league_id"))
                .and_then(JVal::as_i64);
            match lid {
                Some(l) if l >= 0 => !bad_lids.contains(&(l as usize)),
                _ => true,
            }
        })
        .collect();
    if kept.len() == orig_len {
        None
    } else {
        Some(jval_to_string(&JVal::Arr(kept)))
    }
}

/// 旧档升级一次性清洗：
/// 1. 清空历届已完赛 `TACC2`（A 组）与 `TACJ`（B 组）容器的 `playoffs`，彻底消灭历史 A/B 假冠军与重复履历；
/// 2. 清洗全服 `Athlete.career_awards` 中来自 `TACC2` / `TACJ` 的假最佳阵容/假 MVP；
/// 3. 为历届已完赛 `TACC`（S 组）统一季后赛总决赛补写缺失的 `FinalsMvp` 到 `career_awards`。
pub(crate) fn cleanup_historical_fake_ab_awards(ctx: &mut StableServerCtx<'_>) {
    if ctx.save_get_string(AB_CLEAN_KEY).is_some() {
        return;
    }
    // 1) 清空历史已完赛 A/B 容器 playoffs
    for cid in league_comp_ids(ctx) {
        if !is_finalized(ctx, cid) {
            continue;
        }
        if matches!(
            comp_league_name(ctx, cid).as_deref(),
            Some("TACC2") | Some("TACJ")
        ) {
            if let Some(po) = comp_playoff_ids(ctx, cid) {
                if !po.is_empty() {
                    set_comp_playoffs(ctx, cid, &[]);
                }
            }
        }
    }

    // 2) 清洗 Athlete.career_awards 中 TACC2 / TACJ 假奖项
    let bad_lids: Vec<usize> = ["TACC2", "TACJ"]
        .iter()
        .filter_map(|n| league_id_by_name(ctx, n))
        .collect();
    if !bad_lids.is_empty() {
        for aid in ctx.record_ids(RecordKindV1::Athlete) {
            let Some(raw) = ctx.athlete_get_json(aid, "career_awards") else {
                continue;
            };
            if let Some(cleaned) = strip_fake_league_awards_json(&raw, &bad_lids) {
                ctx.athlete_set_json(aid, "career_awards", &cleaned);
            }
        }
    }

    // 3) 历届已完赛 KPL 总决赛补写 FinalsMvp 到 career_awards（幂等去重）
    if let Some(s_lid) = league_id_by_name(ctx, "TACC") {
        for cid in league_comp_ids(ctx) {
            if !is_finalized(ctx, cid) || comp_league_name(ctx, cid).as_deref() != Some("TACC") {
                continue;
            }
            let Some(s_mids) = comp_mids(ctx, cid) else {
                continue;
            };
            let Some(&tag) = s_mids.first() else {
                continue;
            };
            let po_ids = match (
                save_id_list(ctx, &format!("po_sids_{}", tag)),
                save_id_list(ctx, &format!("po_aids_{}", tag)),
            ) {
                (Some(s), Some(a)) if s.len() >= 8 && a.len() >= 8 => {
                    let mut v = Vec::with_capacity(16);
                    for k in 0..8 {
                        v.push(s[k]);
                        v.push(a[k]);
                    }
                    v
                }
                _ => comp_playoff_ids(ctx, cid).unwrap_or_default(),
            };
            let final_mid = if po_ids.len() >= 15 {
                po_ids[14]
            } else if let Some(&m) = po_ids.last() {
                m
            } else {
                continue;
            };
            let Some((champ_tid, _, _)) = match_result(ctx, final_mid) else {
                continue;
            };
            let fin_perfs = aggregate_match_replays(ctx, &[final_mid]);
            let Some(fmvp) = pick_replay_mvp(&fin_perfs, Some(champ_tid)) else {
                continue;
            };
            let year = match_date(ctx, final_mid)
                .get(..4)
                .and_then(|y| y.parse::<i32>().ok())
                .unwrap_or(2026);
            let split_en = ctx
                .record_get_string(RecordKindV1::LeagueCompetition, cid, "league_type")
                .unwrap_or_else(|| "Spring".into());
            let _ = push_athlete_league_award(
                ctx,
                fmvp.aid,
                year,
                s_lid,
                &split_en,
                cid,
                "FinalsMvp",
                (fmvp.avg_rating() * 100.0).round() as i64,
            );
        }
    }

    ctx.save_set_string(AB_CLEAN_KEY, "1");
}

// ============================ 全联盟新闻互通（方案 A：严格白名单） ============================

/// 纯函数：判断一条 `News` JSON 对象是否属于方案 A 公开白名单。
/// - 任何 CN 源（`S/A/B/K甲`）允许互通：`TransferGossip`、`RecruitToOtherTeam`、`transfer_wrap`、`retire_digest`；
/// - 仅 S 组权威源允许互通：`AwardsCeremonyReport`、`league_end`、`season_awards`、`all_pro_selection`、`playoff_qualify`；
/// - 严禁桥接任何私密邮件（转会报价、谈判、续约、训练赛、赞助、决策事件、周报、Meta 报告、战报等）。
pub(crate) fn is_bridgeable_public_news(item: &JVal, from_s_authority: bool) -> bool {
    let title = item.get("title").and_then(JVal::as_str).unwrap_or("");
    let Some(ty) = item.get("ty") else {
        return false;
    };
    let Some(ty_obj) = ty.as_obj() else {
        return false;
    };
    let Some((variant, _)) = ty_obj.first() else {
        return false;
    };
    match variant.as_str() {
        "TransferGossip" | "RecruitToOtherTeam" => true,
        "AwardsCeremonyReport" => from_s_authority,
        "Simple" => {
            if title.contains("news?transfer_wrap.") || title.contains("news?retire_digest.") {
                return true;
            }
            if from_s_authority
                && (title.contains("news?league_end.")
                    || title.contains("news?season_awards.")
                    || title.contains("news?all_pro_selection.")
                    || title.contains("news?playoff_qualify."))
            {
                return true;
            }
            false
        }
        _ => false,
    }
}

/// 纯函数：计算新闻去重指纹（跨队复制同一新闻时恒一致，且对 `is_read/is_archived` 不敏感）。
pub(crate) fn news_fingerprint(item: &JVal) -> String {
    let date = item.get("date").and_then(JVal::as_str).unwrap_or("");
    let day = date.get(..10).unwrap_or(date);
    let title = item.get("title").and_then(JVal::as_str).unwrap_or("");
    let bind = item
        .get("title_bind")
        .map(jval_to_string)
        .unwrap_or_default();
    let ty_sig = match item.get("ty").and_then(JVal::as_obj).and_then(|o| o.first()) {
        Some((var, payload)) => match var.as_str() {
            "TransferGossip" => format!(
                "TG:{}:{}:{}",
                payload.get("athlete_id").and_then(JVal::as_i64).unwrap_or(-1),
                payload.get("buy_team_id").and_then(JVal::as_i64).unwrap_or(-1),
                payload.get("variation").and_then(JVal::as_i64).unwrap_or(-1)
            ),
            "RecruitToOtherTeam" => format!(
                "RO:{}:{}",
                payload.get("athlete_id").and_then(JVal::as_i64).unwrap_or(-1),
                payload.get("team_id").and_then(JVal::as_i64).unwrap_or(-1)
            ),
            "AwardsCeremonyReport" => "ACR".to_string(),
            other => other.to_string(),
        },
        None => String::new(),
    };
    format!("{day}|{ty_sig}|{title}|{bind}")
}

/// 纯函数：把多个来源队的公开白名单新闻合流至玩家收件箱。
/// - `baseline_only == true`（旧档首次初始化）：只记录全部已有指纹，不往玩家收件箱倾倒陈年旧新闻；
/// - 否则按去重指纹与 `max_add` 限流追加，保留原生富文本卡片，并将 `is_read/is_sent/is_favorite/is_archived` 复位为未读。
pub(crate) fn bridge_public_news_into(
    player_news_json: &str,
    sources: &[(bool, &str)],
    seen_fps: &mut Vec<String>,
    baseline_only: bool,
    max_add: usize,
) -> Option<(String, usize)> {
    let mut player_items = match jval_parse(player_news_json) {
        Some(JVal::Arr(v)) => v,
        _ => Vec::new(),
    };
    let mut known: HashSet<String> = seen_fps.iter().cloned().collect();
    for it in &player_items {
        known.insert(news_fingerprint(it));
    }

    let mut added = 0usize;
    let mut fp_dirty = false;
    for &(from_s, src_json) in sources {
        let Some(JVal::Arr(src_items)) = jval_parse(src_json) else {
            continue;
        };
        for item in src_items {
            if !is_bridgeable_public_news(&item, from_s) {
                continue;
            }
            let fp = news_fingerprint(&item);
            if !known.insert(fp.clone()) {
                continue;
            }
            seen_fps.push(fp);
            fp_dirty = true;
            if baseline_only || added >= max_add {
                continue;
            }
            let mut copy = item;
            if let JVal::Obj(ref mut entries) = copy {
                jval_obj_set(entries, "is_read", JVal::Bool(false));
                jval_obj_set(entries, "is_sent", JVal::Bool(false));
                jval_obj_set(entries, "is_favorite", JVal::Bool(false));
                jval_obj_set(entries, "is_archived", JVal::Bool(false));
            }
            player_items.push(copy);
            added += 1;
        }
    }
    if seen_fps.len() > NEWS_BRIDGE_MAX_FPS {
        let excess = seen_fps.len() - NEWS_BRIDGE_MAX_FPS;
        seen_fps.drain(..excess);
    }
    if added > 0 {
        Some((jval_to_string(&JVal::Arr(player_items)), added))
    } else if fp_dirty {
        None
    } else {
        None
    }
}

/// 方案 A 跨组公开新闻桥接：仅对执教中国赛区（KPL / K甲）的人类玩家生效，
/// 每组最多读 1 支代表队（总共 ≤ 5 次 FFI），零热路径压力。
pub(crate) fn sync_kpl_cross_group_news(ctx: &mut StableServerCtx<'_>) {
    let Some(pid) = ctx.player_team_id(0) else {
        return;
    };
    if !team_is_cn(ctx, pid) {
        return;
    }
    let Some(player_news) = ctx.record_get_json(RecordKindV1::Team, pid, "news") else {
        return;
    };

    let table = league_team_table(ctx);
    let mut reps: Vec<(bool, usize)> = Vec::new();
    for (lname, is_s) in [
        ("TACC", true),
        ("TACC2", false),
        ("TACJ", false),
        ("TACJ2", false),
    ] {
        let Some(lid) = league_id_by_name(ctx, lname) else {
            continue;
        };
        let Some((real, other)) = table.get(&lid) else {
            continue;
        };
        let pick = real
            .iter()
            .chain(other.iter())
            .copied()
            .find(|&t| t != pid && !is_cn_filler(ctx, t));
        if let Some(rep_tid) = pick {
            if !reps.iter().any(|(_, t)| *t == rep_tid) {
                reps.push((is_s, rep_tid));
            }
        }
    }
    if reps.is_empty() {
        return;
    }

    let mut owned_sources: Vec<(bool, String)> = Vec::with_capacity(reps.len());
    for (is_s, rep_tid) in reps {
        if let Some(j) = ctx.record_get_json(RecordKindV1::Team, rep_tid, "news") {
            owned_sources.push((is_s, j));
        }
    }
    if owned_sources.is_empty() {
        return;
    }
    let source_refs: Vec<(bool, &str)> = owned_sources
        .iter()
        .map(|(is_s, s)| (*is_s, s.as_str()))
        .collect();

    let baseline_only = ctx.save_get_string(NEWS_BRIDGE_INIT_KEY).is_none();
    let mut seen_fps: Vec<String> = ctx
        .save_get_string(NEWS_BRIDGE_FPS_KEY)
        .map(|s| s.lines().filter(|l| !l.is_empty()).map(str::to_string).collect())
        .unwrap_or_default();
    let prev_fps_len = seen_fps.len();
    let prev_fps_last = seen_fps.last().cloned();

    let res = bridge_public_news_into(
        &player_news,
        &source_refs,
        &mut seen_fps,
        baseline_only,
        NEWS_BRIDGE_PER_TICK_CAP,
    );

    if baseline_only {
        ctx.save_set_string(NEWS_BRIDGE_INIT_KEY, "1");
    }
    if seen_fps.len() != prev_fps_len || seen_fps.last() != prev_fps_last.as_ref() {
        ctx.save_set_string(NEWS_BRIDGE_FPS_KEY, &seen_fps.join("\n"));
    }
    if let Some((next_news, _added)) = res {
        rec_set_json(ctx, RecordKindV1::Team, pid, "news", &next_news);
    }
}

// ============================ 跨组训练赛 + 根除挂名队骚扰 ============================

/// 纯函数：重写 `Team.news` 中来自挂名队的未回复训练赛邀约（`PracticeMatchRequest`, `response_state == "Waiting"`）。
/// - `pick_replacement(day, old_tid, day_busy)` 返回当天无赛程冲突的跨组真实 KPL 战队 `(new_tid, new_name)`；
/// - 若当天所有真队均有比赛冲突（返回 `None`），则直接移除该挂名队骚扰邀约；
/// - 未修改任何条目时返回 `None`。
pub(crate) fn rewrite_practice_requests_in_news<F>(
    news_json: &str,
    fillers: &HashSet<usize>,
    mut pick_replacement: F,
) -> Option<String>
where
    F: FnMut(&str, usize, &HashSet<usize>) -> Option<(usize, String)>,
{
    if fillers.is_empty() || !news_json.contains("PracticeMatchRequest") {
        return None;
    }
    let JVal::Arr(items) = jval_parse(news_json)? else {
        return None;
    };

    // 预收集每个日期收件箱里已有待定/已接受训练赛邀约的对手队，避免同一天重复邀约。
    let mut busy_by_day: HashMap<String, HashSet<usize>> = HashMap::new();
    for it in &items {
        if let Some(ty) = it.get("ty") {
            if let Some(req) = ty.get("PracticeMatchRequest") {
                let st = req
                    .get("response_state")
                    .and_then(JVal::as_str)
                    .unwrap_or("");
                if st == "Waiting" || st == "Accepted" {
                    let day = req
                        .get("match_date")
                        .and_then(JVal::as_str)
                        .unwrap_or("")
                        .get(..10)
                        .unwrap_or("")
                        .to_string();
                    if let Some(tid) = req.get("requesting_team_id").and_then(JVal::as_i64) {
                        if tid >= 0 && !fillers.contains(&(tid as usize)) {
                            busy_by_day.entry(day).or_default().insert(tid as usize);
                        }
                    }
                }
            } else if let Some(acc) = ty.get("PracticeMatchAccepted") {
                let day = acc
                    .get("match_date")
                    .and_then(JVal::as_str)
                    .unwrap_or("")
                    .get(..10)
                    .unwrap_or("")
                    .to_string();
                if let Some(tid) = acc.get("other_team_id").and_then(JVal::as_i64) {
                    if tid >= 0 {
                        busy_by_day.entry(day).or_default().insert(tid as usize);
                    }
                }
            }
        }
    }

    let mut changed = false;
    let mut out: Vec<JVal> = Vec::with_capacity(items.len());
    for mut it in items {
        let req_info = it.get("ty").and_then(|ty| ty.get("PracticeMatchRequest")).and_then(|req| {
            let st = req.get("response_state").and_then(JVal::as_str)?;
            if st != "Waiting" {
                return None;
            }
            let tid = req.get("requesting_team_id").and_then(JVal::as_i64)?;
            if tid < 0 || !fillers.contains(&(tid as usize)) {
                return None;
            }
            let day = req
                .get("match_date")
                .and_then(JVal::as_str)
                .unwrap_or("")
                .get(..10)
                .unwrap_or("")
                .to_string();
            Some((tid as usize, day))
        });

        let Some((old_tid, day)) = req_info else {
            out.push(it);
            continue;
        };

        changed = true;
        let busy_set = busy_by_day.entry(day.clone()).or_default();
        let Some((new_tid, new_name)) = pick_replacement(&day, old_tid, busy_set) else {
            // 当天全部真队均有档期冲突 → 直接移除挂名队骚扰邮件。
            continue;
        };
        busy_set.insert(new_tid);

        if let JVal::Obj(ref mut top) = it {
            let old_bind_team = top
                .iter()
                .find(|(k, _)| k == "title_bind")
                .and_then(|(_, v)| v.get("Team"))
                .and_then(JVal::as_str)
                .map(str::to_string);

            if let Some((_, ty_val)) = top.iter_mut().find(|(k, _)| k == "ty") {
                if let JVal::Obj(ref mut ty_entries) = ty_val {
                    if let Some((_, req_val)) =
                        ty_entries.iter_mut().find(|(k, _)| k == "PracticeMatchRequest")
                    {
                        if let JVal::Obj(ref mut req_entries) = req_val {
                            jval_obj_set(
                                req_entries,
                                "requesting_team_id",
                                JVal::Int(new_tid as i64),
                            );
                        }
                    }
                }
            }
            if let Some((_, tb_val)) = top.iter_mut().find(|(k, _)| k == "title_bind") {
                if let JVal::Obj(ref mut tb_entries) = tb_val {
                    jval_obj_set(tb_entries, "Team", JVal::Str(new_name.clone()));
                }
            }
            if let Some(old_name) = old_bind_team {
                if let Some((_, author_val)) = top.iter_mut().find(|(k, _)| k == "author") {
                    if author_val.as_str() == Some(old_name.as_str()) {
                        *author_val = JVal::Str(new_name);
                    }
                }
            }
        }
        out.push(it);
    }

    changed.then(|| jval_to_string(&JVal::Arr(out)))
}

/// 扫描玩家收件箱中来自 12 支挂名队的未回复训练赛邀约，改写为当天无比赛冲突的跨组真实 KPL 战队。
/// 快速路径：收件箱无 `PracticeMatchRequest` 或无 `Waiting` 时零解析、零 `Match` 扫描直接返回。
pub(crate) fn rewrite_kpl_practice_requests(ctx: &mut StableServerCtx<'_>) {
    let Some(pid) = ctx.player_team_id(0) else {
        return;
    };
    let kpl_lids: HashSet<usize> = ["TACC", "TACC2", "TACJ"]
        .iter()
        .filter_map(|n| league_id_by_name(ctx, n))
        .collect();
    let Some(player_lid) = team_league(ctx, pid) else {
        return;
    };
    if !kpl_lids.contains(&player_lid) {
        return;
    }
    let Some(news_json) = ctx.record_get_json(RecordKindV1::Team, pid, "news") else {
        return;
    };
    if !news_json.contains("PracticeMatchRequest") || !news_json.contains("Waiting") {
        return;
    }

    let fillers: HashSet<usize> = filler_ids(ctx).into_iter().collect();
    if fillers.is_empty() {
        return;
    }
    let real_kpl = all_real_kpl_team_ids(ctx);
    let mut cross_group: Vec<usize> = Vec::new();
    let mut same_group: Vec<usize> = Vec::new();
    for &t in &real_kpl {
        if t == pid {
            continue;
        }
        if team_league(ctx, t) != Some(player_lid) {
            cross_group.push(t);
        } else {
            same_group.push(t);
        }
    }

    // 惰性按日构建赛程占用表：仅当真存在挂名队待回复邀约时才扫 Match。
    let mut sched_by_day: Option<HashMap<String, HashSet<usize>>> = None;

    let next = rewrite_practice_requests_in_news(&news_json, &fillers, |day, old_tid, inbox_busy| {
        let sched = sched_by_day.get_or_insert_with(|| {
            let mut map: HashMap<String, HashSet<usize>> = HashMap::new();
            for mid in ctx.record_ids(RecordKindV1::Match) {
                let d = match_date(ctx, mid);
                if d.len() < 10 || d.starts_with("2099") {
                    continue;
                }
                let day_key = d[..10].to_string();
                let entry = map.entry(day_key).or_default();
                if let Some(t1) = concrete_team(ctx, mid, "team1") {
                    entry.insert(t1);
                }
                if let Some(t2) = concrete_team(ctx, mid, "team2") {
                    entry.insert(t2);
                }
            }
            map
        });

        let busy_sched = sched.get(day);
        let is_free = |t: usize| -> bool {
            !inbox_busy.contains(&t) && !busy_sched.map_or(false, |s| s.contains(&t))
        };

        let mut free_cross: Vec<usize> = cross_group.iter().copied().filter(|&t| is_free(t)).collect();
        let pool = if !free_cross.is_empty() {
            &mut free_cross
        } else {
            let free_same: Vec<usize> = same_group.iter().copied().filter(|&t| is_free(t)).collect();
            if free_same.is_empty() {
                return None;
            }
            free_cross = free_same;
            &mut free_cross
        };
        // 确定性哈希轮选，避免总挑同一支队。
        let mut h: u64 = 0xcbf29ce484222325;
        for b in day.as_bytes() {
            h ^= *b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        h ^= (old_tid as u64).wrapping_mul(0x9e3779b97f4a7c15);
        h ^= (pid as u64).wrapping_mul(0xbf58476d1ce4e5b9);
        let chosen = pool[(h as usize) % pool.len()];
        Some((chosen, team_name(ctx, chosen)))
    });

    if let Some(updated) = next {
        rec_set_json(ctx, RecordKindV1::Team, pid, "news", &updated);
    }
}
