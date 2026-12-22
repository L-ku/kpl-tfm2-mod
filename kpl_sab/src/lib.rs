//! KPL SAB mod — phase 1: per-region player naming + ages + ability, TEAM-AWARE.
//!
//! Renames China-region athletes to real KPL names matched to their TEAM +
//! LANE, and sets ability stats. Only the listed starters/rotation get KPL
//! names — free agents, K甲 teams, and extra bench athletes keep their default
//! names (avoids duplicates / wrong-team assignments).
//!
//!
//! 2.4.2 (2026-12-22): 根治春季/秋季国际杯错乱与「东部挑战者杯只有 15 个队」的引擎+模组全链路 bug：
//!   - 根治 `TACC`（S 组）赛后积分表撞重导致引擎 `comp_ranking(TACC)` 硬中断（只返回 6–9 队，进而触发
//!     5/4 抽签东部挑战者杯 15 队/非 16 队兜底破坏瑞士轮）：Day 7 总决赛后改为按统一季后赛真实 1–10 名
//!     写入无撞重 10 队积分表（`S_STANDINGS_POST_PO_VER = "2"`，兼容旧档自动自愈），同时把 S 组真实第三轮
//!     常规赛战绩永久留存在 `po_s_r3_standings_{tag}` 供综合赛制面板显示；
//!   - 根治 `TACC`(region 1) 与 `TACJ2`(region 5) 跨区重队导致瑞士轮 `team_seeds`/`groups[0]` 坍缩成 15 队、
//!     第 2 轮奇数桶配对瘫痪：`rr_all_pairs` / `sync_unplayed_kgl_comp` / `make_single_rr` / `seat` 全面兼容
//!     11 队自建队 Expansion 模式 K甲（90→55 场、11 轮单循环），增加 `sanitize_kgl_standings_overlap` 清理
//!     已完赛 K甲 跨区残队；
//!   - 新增赛前 Mode-2 瑞士轮 15→16 自愈（`heal_swiss_dup_15_to_16`），补齐春季 `cn_spring_rank_before` 的 K甲
//!     尾部兜底与秋季 `Pool::Annual` 的东区不足 16 队补齐（`extend_challenger_fallback`），扩展
//!     `maybe_swap_cup_fillers` 跨杯查重覆盖 K甲/自建队，并在 `kpl_diag_chall` 输出各赛区席位分布诊断。
//!
//! 2.4.1 (2026-12-21): 修复第二轮卡位赛未开打前 A1/A2 提前出现在 S 组（及 B1/B2 提前出现在 A 组）的 bug：
//!   - `maybe_cards` 布置卡位赛阶段不再用 `new_groups(2)` 提前搬队，改为维持第二轮原分组（S5/S6 留 S、A1/A2 留 A、
//!     B1/B2 留 B），仅在 4 场 BO7 全部打完后按真实胜负搬队与重写第三轮赛程；窗口期内同步清理引擎写入 S 容器的
//!     卡位赛临时胜负并自动自愈 v2.4.0 遗留档；
//!   - `maybe_reset_rounds` 落盘第二轮终局积分快照 `rr_standings_{tag}_2`，`publish_sab_board` 在卡位赛窗口期内保持
//!     `round = 2` 并锁定展示第二轮原班三组与卡位线配色，打完 4 场 BO7 后再切入第 3 轮。
//!
//! 2.4.0 (2026-12-21): KPL 三组大一统、唯一总冠军、新闻/语言/训练赛互通与第一轮面板适配：
//!   - KPL 三组大一统（`unify_cn_region`）：`TACC`/`TACC2`/`TACJ`（S/A/B）全员并入 `region_id = 1`
//!     （「中国」），`TACJ2`（K甲）独立守住 `region_id = 5, division = 0`（「K甲」），365 天零崩溃；
//!     球探、单排国服、排名页、青训与转会流言 S/A/B 全面合体，客户端 `rank.ui` 自动叠加分组徽标；
//!   - 彻底废除 `maybe_fill_b_playoffs`，B 组永久 `playoffs = []`，A 组季后赛期保持 8 槽、Day 7 后
//!     清空 `playoffs = []`，确保全联盟唯一 KPL 总冠军；Day 7 恢复 `S.standings` 时将 A1–A4 替入后 4 席，
//!     修复 A 组夺冠吞奖杯与赞助商目标奖金，并同步修复 `publish_sab_board` S6 防重与旧档历史假奖清洗；
//!   - 全服 CN 语言双向镜像（`"1"` ↔ `"5"` 取 `max`，外援不白送）、旧档 B 组单排分合服继承、方案 A
//!     跨组公开新闻桥接 + 补齐 3 处全 18 队广播、挂名队训练赛邀约自动改写为跨组真实 KPL 战队；
//!   - 综合赛制面板常规赛第一轮动态切为「常规赛分组 / 一组·二组·三组」与 1–2 S / 3–4 A / 5–6 B 配色。
//!
//! 2.3.0 (2026-12-20): KPL 奖金财务直入收支明细 + 15 场季后赛 + 全套 KPL 荣誉体系与颁奖盛典动画：
//!   - 取消多余 3-4 名排位赛改为标准 15 场 BO7 季后赛（败决负者第 3、败四负者第 4，向下兼容旧档 16 场）；
//!     总决赛前按真实前 10 名武装原生 `TACC` 10 档阶梯奖金表（`[10,5,3.5,2.5,2,1.5,1.2,1,0.8,0.6]` 亿），
//!     奖金 100% 自动记入俱乐部财务收支明细（`FinanceReport.incomes`），总决赛后立即恢复 S 组积分表，
//!     并同步提档年度总决赛奖金为 `[35,18,9,5,2.5]` 亿且修复旧版低余额俱乐部的奖金倍率 bug；
//!   - 常规赛全 18 队（S+A+B 三轮含 4 场 BO7 卡位赛）数据合并写回 `S.statistics` 并按组别实力加权
//!     （S×1.15 / A×1.00 / B×0.85），重做 KPL 最佳阵容（一/二/三阵 15 人，写回原生 `all_pro` 与
//!     选手 `career_awards`）、新增「五大分路王」（对抗/打野/中路/发育/游走 + 招牌英雄）、常规赛 MVP、
//!     季后赛全 15 场 MVP、总决赛 FMVP（含招牌英雄）、最佳新秀、突破战队与最佳主教练、国际杯 FMVP
//!     及年终「KPL 年度荣耀盛典」（年度最佳选手 / 年度最佳阵容 / 年度最佳俱乐部 / 年度最佳新秀），
//!     支持老档读档自动静默回填历史战绩；
//!   - 客户端 Home「综合赛制」新增第 5 页签「荣誉殿堂」（历届荣誉墙 + 分路王/最佳阵双视图），
//!     并新增全屏交互式「KPL 颁奖盛典」动画（复用原版舞台、幕布、主持人、图标与 BGM/SFX，
//!     叠加聚光灯、揭晓流光、金色彩带雨与三重礼花，支持一键重播与无侵入式邀请函）。
//!
//! 2.2.6 (2026-12-20): 修复 0.8.0 年总榜仅 12 队、春季杯赛席位错乱与跨年杯赛崩塌：
//!   - `engine6_ranking` 与 `masters_ranking` 全面兼容 0.8.0 种子双败（5/6 名在 `slot0/1`）、
//!     0.6.5 旧双败与单败淘汰制，彻底修复 0.8.0 新档海外四大主赛区返回 `None` 导致年总榜只剩 CN 12 队的问题；
//!   - 修复春季赛后大师赛与 5 月挑战者杯席位错乱：`cn_spring_rank_before` 补齐 1-18 名（含 `po_b_{tag}` B 组顺位），
//!     彻底解决东区挑战者杯 10+ CN 席位恒触发 `Mismatch` 的缺陷；`maybe_swap_cup_fillers` 改为 `Masters`
//!     优先于 `Challengers` 且按 ±60 天同窗独立去重，消除「挑战者杯反踢大师赛冠军」与第二年跨年踢强队；
//!     并在 `after_management_tick` 补接杯赛修队、取消空容器误锁死，抽签落地当刻即生效；
//!   - 修复跨年多赛季致命缺陷：`annual_table`/`find_comp`/`find_masters_comp`/`current_qual_tag`/
//!     `drop_duplicate_qual`/`retime_schedule` 与 `current_season_champions_comps` 全部按当前赛季年份隔离，
//!     杜绝第二年误把去年夏季/大师赛算入今年积分、误把今年年总容器判作多余容器扔进 2099，并适配 0.8.0 瑞士轮改期。
//! 2.2.5 (2026-12-19): 年总擂台赛零背靠背与全链路性能优化：
//!   - 年总擂台资格赛（6×6 跨组 36 场）改为 4 个对称 3×3 块并在 `SeasonTail` 分配 13 天
//!     （Day 6 中段休赛日，`TAIL_QUAL_DAYS = 13`、`TAIL_GAP_AFTER_DRAW = 10`），大师组与
//!     精英组全部 12 队均零背靠背（间隔 ≥ 2 天），同时保持年总小组赛 12-09 开打、12-31 收官不变；
//!     同步升级 `QUAL_SCHED_VER = "3"`，未开打老档自动重排；
//!   - 服务端热路径优化：将 `kpl_pack_signal` / `league_by_name` / `league_region` / `prizes_zeroed` /
//!     `masters_tids` / `masters_done` / `autumn_checked` / `discard_champ_done` / `champ_bo_tc_done`
//!     提升至跨 tick 缓存；`league_comp_ids` / `tour_comp_ids` / `champions_comps` / `existing_qual_tags`
//!     按 tick 复用；`MatchFinished` 保留单调完赛集并合并同批事件；`save_diag_if_changed` 消除
//!     `before_management_tick` 诊断键每 tick 重复写盘；关闭 `PERF_LOG` 时消除无谓 `Instant`/字符串分配；
//!   - 客户端 60 FPS UI 优化：面板关闭时直接跳过 85+ 次/帧子树巡检，打开时节流全量节点绑定巡检、
//!     仅在切页/打开/子树变化时调用 `po_apply_page`，且 `po_redraw` 仅按数据源签名增量重绘当前页签。
//! 2.2.4 (2026-12-19): 工程稳固与同进程切档修复：
//!   - 修复同进程返回主菜单切换另一份存档或开新档时 `START_DONE` 跳过整套初始化、`CURSOR`
//!     事件游标与跨档缓存/`DRAFT_OBS`/客户端面板残留的问题；
//!   - 5Ban 真机反射单测改为从宿主 `.rdata` 动态定位 `ServerVtableV1::save_version`，移除过期 RVA 硬编码；
//!   - 全面加固自建队与改名换徽兼容：`sync_seat_anchors` 持久化席位锚点与初始临时席位、原生主场名与
//!     S/A/B 唯一缺口兜底、无条件防队徽/重名劫持（兼容教练生涯跳槽）、夏季席位赛纳入 `summer_final_day`
//!     与 K甲 季后赛末日、夏季抽签活体定位未开打 K甲 容器、`sab_comps_live` 多数票防 K甲 劫持、
//!     `rename_cn_all` 跨转会保留全部 KPL 真实选手名，数据包自检全面适配；
//!   - 将原 2.3 万行单文件 `lib.rs` 拆分为 14 个职责清晰的生产模块 + `tests.rs`，把所有 `Match`
//!     写操作统一收口至 `match_ops` 领域守卫层，加固 JSON 解析/替换边界并新增 `FakeServer` 行为单测（135/135 全绿、0 warnings）。
//! 2.2.3 (2026-12-19): 修「当天无比赛但过日后战队聊天反复触发败后指责/自责对话」的 bug：
//! 原版 `squad_talk` 收集近 60 天已完成比赛时不设 `<= today` 上界，而 `remove_card_matches`
//! 与 `maybe_seat_tournament` 在完赛后把已打完的卡位赛/席位赛日期改回了 `2099-12-31`，导致
//! 只要输过一场卡位赛/席位赛就会永远占住「最近一场」并每天被当成「昨天刚输」。现统一通过
//! `park_unplayed_match` 禁止把已开打/已完赛比赛改写到 `2099-12-31`，并在 `on_server_start`
//! 中 `START_DONE` 之前加 `heal_played_2099_dates` 自动把老存档里已完赛的 `2099` 场次恢复为真实历史日期。
//! 2.2.2 (2026-12-19): 修第二轮卡位赛读档/换季后被覆盖回 BO5 的问题：`set_bo` 遍历
//! `LeagueCompetition.matches` 时排除挂在尾部的 `card_mids`；`set_need_win` 增加未开局
//! 保护（`!match_has_any_set`）；`maybe_cards` 窗口期内对未开打卡位赛自愈回 BO7（need_win=4）。
//! 2.2.1 (2026-12-18): 挑战者杯选队按容器实际队数选（不再写死 8；0.8.0 容器 16 队）；
//! 5 月那届只有 CN 赛区按刚打完的春季统一季后赛名次重排（东区 CN 席位，排除
//! 本届大师赛参赛队），KR/西区保持引擎原生；11/12 月那届按年总积分榜东/西各自
//! 排除年总 16 队后取本容器队数。补上每 tick 接线（原来只在读档跑）。
//! 2.1.1 (2026-12-07):
//!   - 推档性能热修：将年总 7 人大名单与 AI 大师轮换从 `before_management_tick` 移出，改为
//!     事件驱动（读档/写队/比赛完结/转会/Home 面板点击）+ `PlayedCache.team_snaps` 单次跨帧缓存，
//!     并修复未抽签空壳 `Champions` 容器与历史已完赛年份误激活全年扫描的问题，日常推档 0ms/tick。
//!
//! 2.1.0 (2026-12-07):
//!   - 5Ban 位（Mod 服务端自动驱动原生 `3+2` 两阶段分段 5Ban）：单机生涯新档与
//!     既有老存档进档自动启用两阶段分段 5Ban（第一阶段各 3Ban+3Pick，第二阶段各
//!     2Ban+2Pick；绝不篡改玩家全局 BP / 经典模式选择，英雄池不足时引擎自动回退），
//!     并在 Home「综合赛制 → 年总大名单」右上角提供 `BP: 5Ban(3+2) / 原版3Ban` 一键切换。
//!   - 年总杯赛（`Champions`）赛制与分组升级：小组赛改为 BO5、淘汰赛改为 BO7；
//!     小组赛 4 组抽签修正为每组固定「2 支直进 8 强 + 2 支资格赛晋级队」，且
//!     年总积分榜第 1 与第 2 绝不同组（保留抽签随机性的最小双射调组）。
//!   - 年总 7 人锁定大名单 & 直进 8 强小组赛大师轮换：16 强自动预填最优 7 人
//!     （过滤 ≤56 分凑数青训），Home 综合赛制新增第 4 页签「年总大名单」支持赛前微调；
//!     选手首发页实现 7 人锁定与赛点局强制轮换硬性拦截；AI 直进队自动切轮换策略。
//!   - KPL 转播级大师轮换动画（`post_render` 顶层矢量绘制 + 音效）：BP 开场 2.8s
//!     黑金流光横幅（己方与 AI 对手换人皆播、双队同局队列连播、下场⇄登场对调、
//!     7 人灯珠脉冲点亮）+ 首发页排入替补 0.9s 青金扫光反馈。
//!
//! 2.0.5 (2026-12-03): 挑战者杯选队按**这届杯赛的日期**分两套口径（见
//! `challenger_pool_for`）：排在年总资格赛之后的届（11/12 月）排除本届年总
//! 16 队、池子取年总积分榜；排在资格赛之前的届（5 月，与大师赛同窗口）排除
//! 本届大师赛参赛队、池子取刚打完的春季官方名次，并按东西赛区分别取队。
//! 幂等键从「最老资格赛 tag」（永远命中同一条、之后整季跳过）改为每届容器
//! 自己的首场 Match id。顺手修性能：`annual_table`（实测 178ms）原先每帧无条件
//! 先算一遍再判断有没有待办杯赛，现改为无待办直接返回、需要时才惰性构建。
//!
//! 2.0.4 (2026-12-03): 大师赛（世界挑战者杯）CN 席位按统一季后赛官方名次重排。
//! 见 `maybe_fix_masters_cn` 与 `sab_all_s_comps` 的长注释 —— 那里记录了两个
//! 只能靠实存档才发现的坑（联赛反查链停在上一届、引擎预建下一届容器）。

pub(crate) use mod_api_stable::{
    declare_stable_mod, ClientSceneKindV1, CommandResultV1, LogLevel, ManagementEventKindV1,
    RecordKindV1, SceneKindV1, StableClient, StableCommand, StableDraftContext,
    StableDraftDecision, StableDraftHook, StableExtension, StableHost, StableMod,
    StableServerCtx, StableServerExtension, TextAlignXV1, TextAlignYV1, UiEventKindV1,
};
pub(crate) use std::collections::{HashMap, HashSet, VecDeque};
pub(crate) use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, AtomicUsize, Ordering};
pub(crate) use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

mod annual;
mod ban5;
mod cache;
mod client_gala;
mod client_honors;
mod client_rot;
mod client_ui;
mod cups;
mod diag;
mod honors;
mod match_ops;
mod playoffs;
mod roster;
mod rotation;
mod sab;
mod seat;
mod unify;

pub(crate) use annual::*;
pub(crate) use ban5::*;
pub(crate) use cache::*;
pub(crate) use client_gala::*;
pub(crate) use client_honors::*;
pub(crate) use client_rot::*;
pub(crate) use client_ui::*;
pub(crate) use cups::*;
pub(crate) use diag::*;
pub(crate) use honors::*;
pub(crate) use match_ops::*;
pub(crate) use playoffs::*;
pub(crate) use roster::*;
pub(crate) use rotation::*;
pub(crate) use sab::*;
pub(crate) use seat::*;
pub(crate) use unify::*;

#[cfg(test)]
mod tests;

/// 性能诊断开关：开着时把读档/推档的分段耗时写进 `log.txt`。
/// 用来定位「读档推档太慢」到底慢在哪一段 —— 不靠猜。
/// 定位完成后把 `PERF_LOG` 改回 `false`（写日志本身也有开销）。
pub(crate) const PERF_LOG: bool = false;
pub(crate) static PERF_TICKS: AtomicUsize = AtomicUsize::new(0);
pub(crate) static CURSOR: AtomicU64 = AtomicU64::new(0);

/// 计算进服 / 切档时 `CURSOR` 的同步起点：
/// - 若宿主跨存档保留了进程级事件环缓冲，跳到当前最大 `seq`，防止上一份存档残留事件被重放到新档；
/// - 若宿主清空了缓冲或将 `seq` 归零，`existing_seqs` 为空，返回 `0`，避免新档被上一份存档的高水位盲掉。
pub(crate) fn resolve_cursor_on_server_start(existing_seqs: &[u64]) -> u64 {
    existing_seqs.iter().copied().max().unwrap_or(0)
}

/// 进服 / 切档 / 开新档时重置所有进程级运行态，保证同进程多次换档完全隔离。
pub(crate) fn reset_server_session_state(ctx: &StableServerCtx<'_>) {
    played_cache_full_reset();
    cache_clear();
    let seqs: Vec<u64> = ctx
        .management_events_after(0)
        .into_iter()
        .map(|e| e.seq)
        .collect();
    CURSOR.store(resolve_cursor_on_server_start(&seqs), Ordering::SeqCst);
    draft_obs_map()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
    PERF_TICKS.store(0, Ordering::Relaxed);
    SAB_TICKS.store(0, Ordering::Relaxed);
    PO_TICKS.store(0, Ordering::Relaxed);
    PO_TICKS2.store(0, Ordering::Relaxed);
    RF_TICKS.store(0, Ordering::Relaxed);
}


pub(crate) struct KplNaming;

impl StableServerExtension for KplNaming {
    fn on_server_start(&self, ctx: &mut StableServerCtx<'_>) {
        // 进服 / 读档 / 同进程切档或开新档：先重置所有进程级缓存、事件游标 CURSOR、
        // 选人观察表与节流计数，确保上一份存档的任何运行态都不会污染新档。
        // 下方全部初始化步骤均已幂等（各自以存档键或状态守卫保护），不再使用进程全局
        // 一次性早退开关，保证同进程切换多份存档或开新档时每份都完整初始化。
        reset_server_session_state(ctx);
        // 单机 5Ban（3+2 两阶段分段）：按当前存档键 `kpl_ban5_mode` 同步到新档 World。
        init_ban5_on_server_start(ctx);
        // 老存档自愈：把旧版误改回 2099-12-31 的已完赛卡位赛/席位赛恢复成真实历史日期。
        heal_played_2099_dates(ctx);
        // 读档耗时诊断：只在开启时才计时，结果写 `kpl_diag_perf`。
        // 用户反馈「读档推档太慢」，但不能靠猜 —— 先把每一段的真实毫秒数测出来。
        let mut perf = String::new();
        let mut lap = |name: &str, t: &mut std::time::Instant| {
            perf.push_str(&format!("{}={}ms ", name, t.elapsed().as_millis()));
            *t = std::time::Instant::now();
        };
        let mut t = std::time::Instant::now();
        // 先固化 CN 席位锚点（kpl_seat_canon_map / 初始 temp_seat_holder），确保局内改名+换自定义队徽
        // 或大厅已改名+换队徽（靠主场/唯一缺口认回）的 KPL 真队在整个存档生命周期内稳定保留身份。
        sync_seat_anchors(ctx);
        rename_china(ctx);
        lap("rename_china", &mut t);
        fix_roles(ctx);
        lap("fix_roles", &mut t);
        rename_bench(ctx);
        lap("rename_bench", &mut t);
        rename_cn_all(ctx);
        lap("rename_cn_all", &mut t);
        set_bo(ctx);
        // 挂名队不许买人（开档时先清一次，之后每个 tick 复查）。
        block_filler_transfers(ctx);
        lap("block_transfers", &mut t);
        // S/A/B 同级 + KPL 三组大一统（`TACJ` 并入 `region 1`，`TACJ2` 独立守 `region 5, div 0`）。
        unify_cn_region(ctx);
        enforce_same_tier(ctx);
        sync_cn_languages(ctx);
        sync_cn_soloranks(ctx);
        lap("same_tier+unify", &mut t);
        zero_ab_prizes(ctx);
        guard_kpl_all_pro(ctx);
        lap("zero_prizes", &mut t);
        // 数据包自检：只装本 mod 时所有认队名的逻辑都会静默跳过，这里推一次
        // 新闻说明原因（排在任何「认队名」的步骤之前，越早越好）。
        check_data_pack(ctx);
        // 赛季末席位赛：本季 16 场季后赛 + K甲 全打完后，先结算席位归属
        // （K甲前 2 vs 2 个临时席位持有者，2 场 BO7），再抽下一季的分组。
        // **必须排在 `maybe_draw_groups` 之前**：抽签按当时的 `seat_of`/`temp_holders`
        // 取 18 支席位队；席位赛换人若排在抽签之后，下一季抽签就会用旧名单。
        maybe_seat_tournament(ctx);
        // 新档进档：本档还没开打就抽签（18 真队随机分一组/二组/三组），并同步未开打的 K甲 容器（兼容 10/11 队）。
        maybe_draw_groups(ctx);
        sync_unplayed_kgl_comp(ctx);
        // 显示层：读档时按当前轮次对齐「一组/二组/三组」或「S/A/B」。
        sync_display_names(ctx);
        lap("draw+sync", &mut t);
        make_single_rr(ctx);
        lap("make_single_rr", &mut t);
        make_sab_r6(ctx);
        strip_fillers_all(ctx);
        sanitize_kgl_standings_overlap(ctx);
        lap("sab_r6+strip", &mut t);
        maybe_normalize_dates(ctx);
        lap("normalize_dates", &mut t);
        maybe_reset_rounds(ctx);
        lap("reset_rounds", &mut t);
        maybe_regroup(ctx);
        lap("regroup", &mut t);
        maybe_cards(ctx);
        lap("cards", &mut t);
        clear_po_board(ctx);
        maybe_playoffs(ctx);
        lap("playoffs", &mut t);
        // 抽签之后把杯赛里的挂名队/重复队换成没进杯赛的真队（只改杯赛记录）。
        maybe_swap_cup_fillers(ctx);
        lap("swap_cup_fillers", &mut t);
        // 大师赛 CN 席位按官方最终名次重排。**必须排在 `maybe_swap_cup_fillers`
        // 之后**：那一步负责把挂名队换成真队，这里再按官方名次定 CN 席位。
        maybe_fix_masters_cn(ctx);
        lap("masters", &mut t);
        // 资格赛算出的 16 队写进年总容器。**必须排在换队之后**：换队只做「挂名/
        // 重复 → 候选」的粗洗，final16 才是权威名单，排后面才能覆盖它。
        maybe_write_final16(ctx);
        maybe_rebalance_champions_groups(ctx);
        maybe_discard_extra_champions(ctx);
        set_champions_bo(ctx);
        // 秋季三杯（年总 + 同期挑战者杯）改期：整体后移到 SeasonTail 窗口，
        // 避开资格赛。必须在换队之后（换队只认日期前的容器）、dump 之前。
        maybe_fix_autumn_cups(ctx);
        // 挑战者杯选队：队数跟着容器走。5 月那届只改 CN 赛区（东区 CN 席位按
        // 春季季后赛名次，KR/西区引擎原生）；11/12 月那届按年总积分榜东/西重排。
        // 排在改期之后：要等容器建出来（抽签），且改期不放宽「已开打就不动」。
        maybe_write_challengers(ctx);
        lap("final16+autumn", &mut t);
        maybe_repair_moves(ctx);
        maybe_restore_fillers(ctx);
        cleanup_historical_fake_ab_awards(ctx);
        backfill_historical_honors_on_load(ctx);
        maybe_run_kpl_honors(ctx);
        sync_kpl_cross_group_news(ctx);
        rewrite_kpl_practice_requests(ctx);
        lap("repair+restore", &mut t);
        // 诊断：把「这次到底选中了哪三个容器、每个容器打了几场」写进存档键
        // `kpl_diag_season`。只在进服/读档时写一次，不进每 tick 路径。
        // **只在 dump 开关打开时才跑**：实测它占读档 381ms（遍历 24 个
        // LeagueCompetition，每个算 45 次 is_played + 全扫 Team）。
        if dump_enabled(ctx) {
            diag_season(ctx);
        }
        lap("diag_season", &mut t);
        // 诊断：杯赛（大师赛/挑战者杯）记录全量 dump 到桌面文件。
        // 按字段名搜存档是无效方法（实测 0 次命中），只有走记录接口才读得到。
        // 读档时无条件写一份，之后每 tick 由 maybe_dump_cups 在状态变化时重写。
        dump_cups_on_load(ctx);
        lap("dump_cups", &mut t);
        drop(lap);
        ctx.save_set_string("kpl_diag_perf", perf.trim());
        po_log_file(&format!("[start] {}", perf.trim()));
    }

    /// 每个管理 tick 开始前重写一遍季后赛对阵：引擎若在季后赛轮次事件里重新播种
    /// （CN 容器原始引用是 CompetitionRank），这里会立刻改回来，保证当天开打的
    /// 一定是我们的对阵。
    fn before_management_tick(&self, ctx: &mut StableServerCtx<'_>) {
        // 零 FFI 守护单机 5Ban（3+2 分段）与当前存档模式一致。
        let _ = sync_world_ban5_raw(ctx, false);
        // 每个 tick 重新开始，读取缓存从空开始。
        cache_clear();
        played_cache_age();
        // 推档慢的计时诊断：一段一段量，写日志文件（不用存档就能看）。
        // 只在 PERF_LOG 打开、且每 60 个 tick 打一条，避免日志本身拖慢。
        let mut perf = String::new();
        let mut t = if PERF_LOG {
            Some(std::time::Instant::now())
        } else {
            None
        };
        let mut lap = |name: &str, t: &mut Option<std::time::Instant>| {
            if let Some(ref mut ts) = t {
                perf.push_str(&format!("{}={} ", name, ts.elapsed().as_millis()));
                *ts = std::time::Instant::now();
            }
        };
        // S/A/B 同级 + 三组大一统守护（O(1) 跨 tick 短路，绝不扫选手表）。
        unify_cn_region(ctx);
        enforce_same_tier(ctx);
        lap("tier", &mut t);
        // 挂名队不许买人：转会预算清零，防止它们抢真 KPL 队的选手。
        block_filler_transfers(ctx);
        lap("filler", &mut t);
        // 先把 45 场打完的 S/A/B 积分表补回 10 队，再改季后赛对阵。5/4 国际杯
        // 抽签紧跟在 tick 开始后，这一步是抽签前最后一次修正数据的机会。
        maybe_restore_fillers(ctx);
        lap("restore_fillers", &mut t);
        maybe_playoffs(ctx);
        lap("playoffs", &mut t);
        // A/B 组奖金表清零、S 组 10 档阶梯表与年总提档同步，并守护 A/B/S 的 all_pro 占位。
        zero_ab_prizes(ctx);
        guard_kpl_all_pro(ctx);
        lap("zero_prizes", &mut t);
        // 抽签在 tick 里完成；下一次 tick 开始时就能把挂名队换成真队。
        maybe_swap_cup_fillers(ctx);
        lap("swap_fillers", &mut t);
        // 大师赛抽签后、开打前把 CN 席位改成官方最终名次（必须排在换队之后）。
        maybe_fix_masters_cn(ctx);
        lap("masters", &mut t);
        // 资格赛 16 队写进年总容器。排在换队之后（见 on_server_start 注释）。
        maybe_write_final16(ctx);
        maybe_discard_extra_champions(ctx);
        // 抽签建出秋季容器后立刻改期（引擎当天/次日就开打，越早改越好）。
        maybe_fix_autumn_cups(ctx);
        // 挑战者杯选队（同 on_server_start 的顺序）：容器在赛季中途由引擎抽签建出，
        // 只在读档跑会错过窗口；每 tick 跑靠幂等键与跨 tick 短路保持廉价。
        maybe_write_challengers(ctx);
        maybe_rebalance_champions_groups(ctx);
        set_champions_bo(ctx);
        lap("final16+autumn", &mut t);
        drop(lap);
        if PERF_LOG {
            let n = PERF_TICKS.fetch_add(1, Ordering::Relaxed);
            // 前 10 帧每帧都记（冷缓存 → 热缓存的下降曲线全在这几帧里），
            // 之后每 60 帧一条。只记 n%60 会漏掉最关键的下降过程。
            if n < 10 || n % 60 == 0 {
                po_log_file(&format!("[tick#{n}] {}", perf.trim()));
            }
        }
    }

    fn after_management_tick(&self, ctx: &mut StableServerCtx<'_>) {
        // 先收玩家从面板发来的「突围赛挑对手」。
        //
        // ⚠️ 不能直接信任 payload：命令来自客户端，任何玩家都能发。必须校验
        // 「发送者就是有挑选权的那支队」才写存档。`sender_team_id` 由引擎填，
        // 比 `sender_player_id` 再查一遍更直接；两者都没有（本地单机可能如此）
        // 时退回 `player_team_id(0)` 探测。
        apply_breaker_picks(ctx);
        let cursor = CURSOR.load(Ordering::SeqCst);
        let mut nc = cursor;
        let mut need_rename = false;
        // 这一批事件里只要出现过一场 MatchFinished / 一次 SeasonRollover，
        // 「打完」缓存就必须整体作废。批内先全部丢掉、之后重新取——一次
        // after_management_tick 里通常只有 0~2 个事件，代价可以忽略。
        let events = ctx.management_events_after(cursor);
        let cup_may_have_moved = events.iter().any(|ev| {
            matches!(
                ev.kind,
                Some(ManagementEventKindV1::MatchFinished)
                    | Some(ManagementEventKindV1::SeasonRollover)
            )
        });
        // `PlayedCache.done` 只存单调的已完赛 `true`，不在 `MatchFinished` 时整表清空
        // （换季会走 `played_cache_full_reset`，单场回退走 `cache_invalidate`），
        // 避免每个比赛日打完一场后重扫 135+ 场常规赛 FFI；只清 `final16_wait_sig` 让
        // 资格赛定稿后能立刻触发年总 16 强写入。
        if cup_may_have_moved {
            lock_played().final16_wait_sig = None;
        }
        cache_clear();
        let mut pending_match_finished = false;
        for ev in events {
            nc = ev.seq;
            match &ev.kind {
                Some(ManagementEventKindV1::SeasonRollover) => {
                    if pending_match_finished {
                        maybe_reset_rounds(ctx);
                        maybe_regroup(ctx);
                        maybe_cards(ctx);
                        maybe_playoffs(ctx);
                        maybe_restore_fillers(ctx);
                        maybe_seat_tournament(ctx);
                        pending_match_finished = false;
                    }
                    // 新赛季会整批重建 Team / League 记录：挂名队 id 和 division
                    // 都可能变，这两项跨 tick 缓存必须整份作废。
                    played_cache_full_reset();
                    restore_all_ai_rotation(ctx);
                    sync_seat_anchors(ctx);
                    rename_china(ctx);
                    fix_roles(ctx);
                    rename_bench(ctx);
                    rename_cn_all(ctx);
                    maybe_sab_seed(ctx);
                    set_bo(ctx);
                    // 新赛季赞助/预算会重算，挂名队又要清一次。
                    block_filler_transfers(ctx);
                    // 新赛季联赛记录重建后立刻恢复 KPL 三组大一统与 S/A/B 同级，并同步 CN 语言与单排。
                    unify_cn_region(ctx);
                    enforce_same_tier(ctx);
                    sync_cn_languages(ctx);
                    sync_cn_soloranks(ctx);
                    zero_ab_prizes(ctx);
                    guard_kpl_all_pro(ctx);
                    // 每档联赛刚建好（含 6/22 夏季赛 = 转会期开始）：抽签 + push。
                    // 先自检数据包——缺包时抽签必然跳过，让玩家知道是为什么。
                    check_data_pack(ctx);
                    // 席位赛先于抽签结算（见 on_server_start 注释）：若上一季席位赛
                    // 还没结算（极端情况：滚动事件先到），这里补一次；已 done 则原地返回。
                    maybe_seat_tournament(ctx);
                    maybe_draw_groups(ctx);
                    sync_unplayed_kgl_comp(ctx);
                    sync_display_names(ctx);
                    make_single_rr(ctx);
                    make_sab_r6(ctx);
                    strip_fillers_all(ctx);
                    sanitize_kgl_standings_overlap(ctx);
                    maybe_normalize_dates(ctx);
                    maybe_reset_rounds(ctx);
                    maybe_regroup(ctx);
                    maybe_cards(ctx);
                    clear_po_board(ctx);
                    maybe_playoffs(ctx);
                    maybe_repair_moves(ctx);
                }
                // 同一 tick 里多场比赛完结时合并为批尾执行一次，避免连续重复跑 6 个扫描。
                Some(ManagementEventKindV1::MatchFinished) => pending_match_finished = true,
                // 转会完成后可能有新选手进入 CN 赛区，补一次中文名/查重。
                // 全量扫描很贵，而转会期里这个事件是成批来的：只记一笔，
                // 等整批事件处理完再扫一次（见下面 need_rename）。
                Some(ManagementEventKindV1::TransferCompleted) => need_rename = true,
                _ => {}
            }
        }
        if pending_match_finished {
            maybe_reset_rounds(ctx);
            maybe_regroup(ctx);
            maybe_cards(ctx);
            maybe_playoffs(ctx);
            maybe_restore_fillers(ctx);
            sanitize_kgl_standings_overlap(ctx);
            // 席位赛：布置/结算都只由 `MatchFinished` 事件推进（每批事件一次，
            // 幂等键挡重复），不放进每 tick 路径 —— 它要扫 45×3+K甲 的 is_played。
            maybe_seat_tournament(ctx);
        }
        if need_rename {
            lock_played().team_snaps = None;
            rename_cn_all(ctx);
            sync_cn_languages(ctx);
            sync_annual_rotation_if_needed(ctx, true);
        }
        // 诊断：杯赛（大师赛/挑战者杯）状态变化时重写桌面文件。
        // 只挂在这一批里真有 MatchFinished / SeasonRollover 的时候 —— 杯赛
        // 记录不在 tick 缓存里，每 tick 扫描会平白多出几十次 FFI；
        // 而杯赛状态只可能随这两类事件变化。
        if cup_may_have_moved {
            maybe_dump_cups(ctx);
            // 年总积分榜要跟着刷新：一场比赛打完可能改变 7-10 名。
            publish_annual_board(ctx);
            // SAB 组分同理：常规赛每场打完胜/负都在变。
            publish_sab_board(ctx);
            // 资格赛每组打完一场都在变。
            publish_qual_board(ctx);
        }
        // 年总资格赛（擂台赛）：只在「有比赛打完 / 赛季滚动」后推进一次。
        // 它是状态机（布置 → 等打完 → 统计 → BO1 → 定稿），每一步都靠存档键
        // 幂等，重复调用只会原地返回；但每 tick 都调会白读几十个存档键，
        // 所以和杯赛诊断同一个节流口径。
        if cup_may_have_moved {
            maybe_qualification(ctx);
            // ⚠️ **突围赛面板必须在上一步之后发布。**
            // 突围赛的布置就发生在 `maybe_qualification` 内部（定稿阶段调
            // `breaker_winners`）；发布排在前面，布置那一刻写进面板的仍是
            // 布置前的 `v1\tnone`，而下一次发布要等下一场比赛打完 ⇒
            // 面板突围赛页看不见对阵、也看不见挑人按钮。和 11-25 那次
            // 「`publish_qual_board` 排在 `maybe_qualification` 之前」同型。
            publish_breaker_board(ctx);
            sync_annual_rotation_if_needed(ctx, false);
            maybe_run_kpl_honors(ctx);
        }
        // 抽签事件（DrawingTournamentGroup）发生在本 tick 内，不会触发 MatchFinished；
        // 批尾顺手按「洗挂名 → 修正大师赛 CN 席位 → 修正挑战者杯」跑一次（无新容器/已锁定时 O(1) 短路），
        // 确保抽签落地的同一刻杯赛名单就已经是官方季后赛名次。
        maybe_swap_cup_fillers(ctx);
        maybe_fix_masters_cn(ctx);
        maybe_write_challengers(ctx);
        // 跨组训练赛改写（挂名队 → 跨组真队）+ 方案 A 公开新闻桥接（仅对 CN 玩家轻量跑）。
        rewrite_kpl_practice_requests(ctx);
        sync_kpl_cross_group_news(ctx);
        CURSOR.store(nc, Ordering::SeqCst);
    }

    /// 玩家从「综合赛制」面板突围赛页发来的挑对手命令。
    ///
    /// 命令名 `kpl.breaker.pick`，payload = 纯十进制 team id（例：`"42"`）。
    /// 挑选权属于大师 5、大师 6 两支；别人的命令一律 `Pass` 掉，不写任何东西。
    fn handle_command(
        &self,
        ctx: &mut StableServerCtx<'_>,
        cmd: &StableCommand<'_>,
    ) -> CommandResultV1 {
        if cmd.command == "kpl.gala.seen" {
            if let Ok(eid) = std::str::from_utf8(cmd.payload) {
                mark_gala_seen(ctx, eid);
            }
            return CommandResultV1::Handled;
        }
        if cmd.command == "kpl.ban5.toggle" {
            let next_off = ctx.save_get_string(BAN5_MODE_KEY).as_deref() != Some("off");
            let mode_val = if next_off { "off" } else { "split5" };
            ctx.save_set_string(BAN5_MODE_KEY, mode_val);
            BAN5_TARGET_MODE.store(if next_off { 1 } else { 0 }, Ordering::Relaxed);
            let ok = sync_world_ban5_raw(ctx, true);
            let msg = if !ok {
                "err\t当前宿主版本未能定位单机 BP 规则结构，已安全降级为原版默认规则"
            } else if next_off {
                "✓ 已切换为原版默认 3Ban（下一场比赛起生效，不改动全局 BP 选项）。"
            } else {
                "✓ 已启用 KPL 两阶段 5Ban（3+2 分段，下一场比赛起生效，不改动全局 BP 选项）。"
            };
            ctx.emit_event(cmd.reply_target(), "kpl.roster7.ack", msg.as_bytes());
            return CommandResultV1::Handled;
        }
        if cmd.command == "kpl.roster7.toggle" || cmd.command == "kpl.roster7.reset" {
            let Some(sender) = cmd
                .sender_team_id
                .or_else(|| cmd.sender_player_id.and_then(|p| ctx.player_team_id(p)))
                .or_else(|| ctx.player_team_id(0))
            else {
                return CommandResultV1::Pass;
            };
            let res = if cmd.command == "kpl.roster7.reset" {
                accept_roster7_reset(ctx, sender)
            } else {
                let Ok(aid) = std::str::from_utf8(cmd.payload)
                    .ok()
                    .and_then(|s| s.trim().parse::<usize>().ok())
                    .ok_or(())
                else {
                    return CommandResultV1::Pass;
                };
                accept_roster7_toggle(ctx, sender, aid)
            };
            match res {
                Ok(n) => {
                    publish_rot_board(ctx);
                    ctx.emit_event(
                        cmd.reply_target(),
                        "kpl.roster7.ack",
                        format!("ok\t{n}").as_bytes(),
                    );
                }
                Err(why) => {
                    ctx.emit_event(
                        cmd.reply_target(),
                        "kpl.roster7.ack",
                        format!("err\t{why}").as_bytes(),
                    );
                }
            }
            return CommandResultV1::Handled;
        }
        if cmd.command != "kpl.breaker.pick" {
            return CommandResultV1::Pass;
        }
        let Ok(want) = std::str::from_utf8(cmd.payload)
            .ok()
            .and_then(|s| s.trim().parse::<usize>().ok())
            .ok_or(())
        else {
            return CommandResultV1::Pass;
        };
        let Some(sender) = cmd
            .sender_team_id
            .or_else(|| cmd.sender_player_id.and_then(|p| ctx.player_team_id(p)))
        else {
            return CommandResultV1::Pass;
        };
        match accept_breaker_pick(ctx, sender, want) {
            Ok(slot) => {
                // 落地后必须**立刻**重发面板：客户端重绘读的是 `kpl_breaker_board`，
                // 而 tick 路径上的发布只在「有比赛打完」时才跑。不在这里刷新的话，
                // 挑完对手面板仍显示旧的候选名单和旧的按钮 —— 玩家会以为没提交、
                // 再点一次（第二次被 `own` 门拒掉，报「这支队已经挑过了」）。
                publish_breaker_board(ctx);
                ctx.emit_event(
                    cmd.reply_target(),
                    "kpl.breaker.ack",
                    format!("ok\t{slot}\t{want}").as_bytes(),
                );
                CommandResultV1::Handled
            }
            Err(why) => {
                // 拒绝也要回话：面板上要让玩家看见「为什么没成功」，
                // 否则点按钮毫无反应，和「按钮没绑上」分不清。
                ctx.emit_event(
                    cmd.reply_target(),
                    "kpl.breaker.ack",
                    format!("err\t{why}").as_bytes(),
                );
                CommandResultV1::Handled
            }
        }
    }
}

fn init(host: &StableHost) -> StableMod {
    host.log(LogLevel::Info, "[kpl_sab] naming + 5ban + master-rotation + honors-gala + cn-unify v2.4.2 loaded");
    let mut decl = StableMod::new("kpl_sab");
    decl.set_server_extension(KplNaming);
    decl.add_draft_score_hook(RotDraftObserver);
    // 客户端面板与比赛交互：综合赛制五页签（含荣誉殿堂）+ 颁奖盛典全屏动画 + 5Ban + 年总大名单与轮换。
    decl.set_extension(PoExt {
        busy: Arc::new(AtomicBool::new(false)),
        st: Arc::new(Mutex::new(PoState {
            in_game: false,
            open: false,
            frames: 0,
            rows: 0,
            dirty: false,
            fail: 0,
            handlers: false,
            btn_bound: false,
            btn_binds: 0,
            clicks: 0,
            events: 0,
            rebuilds: 0,
            visible_set: false,
            swapped: 0,
            page: 0,
            an_rows: 0,
            sab_rows: 0,
            tabs_bound: false,
            bound: HashSet::new(),
            last_diag: String::new(),
            page_touched: false,
            brk_msg: String::new(),
            brk_pending: 0,
            brk_btn_teams: Vec::new(),
            rot_p_rows: 0,
            rot_d_rows: 0,
            rot_btn_aids: Vec::new(),
            rot_pending: 0,
            rot_msg: String::new(),
            hon_hist_rows: 0,
            hon_mode: 0,
            hon_sel_id: String::new(),
            hon_hist_ids: Vec::new(),
            gala: GalaRuntime::default(),
            lineup_last_match: None,
            lineup_prev_rem: None,
            lineup_pulse: None,
            bcast_last_sig: String::new(),
            bcast_queue: VecDeque::new(),
            bcast_elapsed_us: 0,
            bcast_enter_sfx: false,
            bcast_dot_sfx: false,
            client_rosters: HashMap::new(),
            client_rosters_season: 0,
            applied_page: None,
            page_sigs: Default::default(),
            header_po_sig: String::new(),
            rank_badge_text: String::new(),
        })),
    });
    decl
}

declare_stable_mod!(init);

