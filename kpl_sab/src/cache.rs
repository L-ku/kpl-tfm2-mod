use crate::*;

// ============================ 每 tick 读取缓存 ============================
// 主机 API 的 `record_get_json` 每次都是「先问长度、再取内容」两次 FFI 调用
// 外加一次 JSON 解析。一个 management tick 里同一批记录会被六七个函数各读
// 一遍（45 场 × 3 个容器 × maybe_reset_rounds / maybe_regroup / maybe_cards /
// maybe_playoffs / maybe_restore_fillers / maybe_fill_b_playoffs），另外
// `comp_league_name` 每被调一次就要把全部 League 扫一遍，而它自己在
// `sab_comps` 里是逐容器调的 —— 光派生 S/A/B 容器 id 这一件事每 tick 就有
// 几百次多余的 FFI。
//
// 这里加一层 per-tick 缓存：tick 开始时清空；**任何写操作会让相关条目失效**，
// 保证同一个 tick 里写过的记录不会读到旧值。
//
// 用全局 Mutex 而不是 thread_local：钩子是否总在同一个线程上跑是主机的实现细节，
// 用线程局部变量的话，`before_management_tick` 里的写操作只会让**当前线程**那份
// 缓存失效，另一个线程上的副本照样留着旧值 —— 那就是静默的数据错误。
pub(crate) static TICK_CACHE: OnceLock<Mutex<TickCache>> = OnceLock::new();

pub(crate) fn tick_cache() -> &'static Mutex<TickCache> {
    TICK_CACHE.get_or_init(|| Mutex::new(TickCache::default()))
}

/// 拿缓存锁；毒化（别的线程 panic 过）时继续用里面的值，不要让整局游戏跟着炸。
pub(crate) fn lock_tick() -> std::sync::MutexGuard<'static, TickCache> {
    tick_cache().lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Default)]
pub(crate) struct TickCache {
    /// Match.running_state 原始 JSON（is_played / match_result 共用）。
    pub(crate) running: HashMap<usize, Option<String>>,
    /// Match.team1 / team2 的原始 JSON；bool = 是不是 team2。
    /// `match_team`（宽松解析）/ `po_team`（只认 Normal）/ `concrete_team` 共用。
    pub(crate) match_side: HashMap<(usize, bool), Option<String>>,
    pub(crate) match_date: HashMap<usize, String>,
    pub(crate) team_name: HashMap<usize, String>,
    pub(crate) team_league: HashMap<usize, Option<usize>>,
    pub(crate) comp_mids: HashMap<usize, Option<Vec<usize>>>,
    /// competition id → 所属联赛名（整张表一次建好，`Some` = 已建）。
    pub(crate) comp_league_map: Option<HashMap<usize, Option<String>>>,
    /// key = want_finalized
    pub(crate) cn_comps: HashMap<bool, Vec<usize>>,
    pub(crate) sab: Option<Option<SabComps>>,
    pub(crate) sab_all: Option<Option<SabComps>>,
    pub(crate) league_by_name: HashMap<String, Option<usize>>,
    pub(crate) real_teams: Option<Vec<usize>>,
    /// Team.logo（如 `t11`）按 team id 的 per-tick 缓存；`None` = 读不到。
    pub(crate) team_logo: HashMap<usize, Option<String>>,
    /// Team.stadium.name（如 `Serpent Hall`）按 team id 的 per-tick 缓存。
    pub(crate) team_stadium: HashMap<usize, Option<String>>,
    /// 存档中是否检测到明确 `kpl_real` 信号（原名或 `t10..t79` 队徽数量达标）。
    pub(crate) kpl_pack_signal: Option<bool>,
    /// 持久化席位锚点映射（来自存档键 `kpl_seat_canon_map`）。
    pub(crate) seat_canon_map: Option<HashMap<usize, String>>,
    /// 临时席位归属（team id 列表，来自存档键 `temp_seat_holder`）。
    pub(crate) temp_holder_cache: Option<Vec<usize>>,
    /// League.region_id 按 league id 的 per-tick 缓存（`team_region` 用）。
    pub(crate) league_region: HashMap<usize, Option<i64>>,
    /// `player_team_id(0)` 且属于 CN 联赛时的 team id（`seat_of` 用）。
    pub(crate) player_team: Option<Option<usize>>,
    /// 当 tick 缓存的 `record_ids(LeagueCompetition)`，避免单 tick 内重复 FFI 拉全表。
    pub(crate) league_comp_ids: Option<Vec<usize>>,
    /// 当 tick 缓存的 `record_ids(TournamentCompetition)`，供各杯赛守卫共用。
    pub(crate) tour_comp_ids: Option<Vec<usize>>,
    /// 当 tick 缓存的 `champions_comps`，供年总 5 个函数复用。
    pub(crate) champions_comps: Option<Vec<usize>>,
    /// 当 tick 缓存的 `existing_qual_tags`（避免单 tick 多次全扫 `save_keys()`）。
    pub(crate) existing_qual_tags: Option<Vec<usize>>,
}

pub(crate) fn cache_clear() {
    *lock_tick() = TickCache::default();
}

// ---- 跨 tick 的「这场打完了吗」缓存 ----
// `before_management_tick` 每个 tick 都要把 45×3 场常规赛挨个问一遍
// （maybe_normalize_dates / maybe_reset_rounds / maybe_regroup / maybe_cards /
// maybe_playoffs / maybe_restore_fillers / maybe_fill_b_playoffs），一个 tick
// 就是几百到上千次 record_get_json。而赛季越往后，其中「已经打完」的场次
// 占比越高、答案也越不会再变。
//
// ⚠️ 铁律：这个缓存**只记「已打完」，绝不记「没打完」**。
// 一场比赛只会从「没打完」变成「打完」，不会反过来；所以记住 `true` 是单调的、
// 跨 tick 复用绝对安全。反过来，如果也缓存 `false`，那么一旦有一次
// MatchFinished 事件没送到（主机事件积压有上限，属于实现细节），已打完的比赛
// 就会被当成没打完，卡位赛/重分组会错过「第 30 场」这个只出现一次的窗口
// ——轮次清零、重分组本身幂等，漏了还能补；卡位赛的窗口漏了就整季没了。
// 所以「没打完」一律现读。省下来的仍然是绝大部分：赛季中后期绝大多数场次
// 命中缓存，一次 FFI 都不用发。
pub(crate) static PLAYED_CACHE: OnceLock<Mutex<PlayedCache>> = OnceLock::new();

pub(crate) fn played_cache() -> &'static Mutex<PlayedCache> {
    PLAYED_CACHE.get_or_init(|| Mutex::new(PlayedCache::default()))
}

pub(crate) fn lock_played() -> MutexGuard<'static, PlayedCache> {
    played_cache().lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Default)]
pub(crate) struct PlayedCache {
    /// 只放「已打完」的 match id。
    pub(crate) done: HashSet<usize>,
    pub(crate) ticks: u32,
    /// 所有「名字是挂名队名」的 Team id。
    ///
    /// 放在这个**跨 tick** 缓存里（而不是 per-tick 的 `TickCache`）：
    /// `block_filler_transfers` 每帧都要它，而算一次要读 120 个队名。
    /// 实测 2026-11-28：放在 TickCache 里等于每帧都重算 ⇒ 每帧 66ms。
    /// 挂名队 id 只在赛季重建时才可能变，所以跟着 `played_cache_reset()`
    /// （SeasonRollover / 读档时调用）一起作废就够了。
    pub(crate) filler_ids: Option<Vec<usize>>,
    /// `enforce_same_tier` 是否已做过。division 只可能被赛季重建改回，
    /// 同样放在跨 tick 缓存里（实测每帧 237ms，几乎全是重复读同一批 division）。
    pub(crate) tier_enforced: bool,
    /// 联赛 id → (真 KPL 队, 其余队)，各自已排序。
    ///
    /// `maybe_restore_fillers` / `filler_ids_for` 每帧都要按联赛筛队伍，
    /// 而每次筛都要读 120 个队名 + league_id。实测 2026-11-28：
    /// 这一项每帧 149~227ms（三个容器各扫一遍）。
    /// 队-联赛归属只在赛季重建时变 ⇒ 跟着 `played_cache_full_reset()` 作废。
    pub(crate) teams_by_league: Option<HashMap<usize, (Vec<usize>, Vec<usize>)>>,
    /// 跨 tick 缓存的 S/A/B 容器解析结果，守卫是「当前 LeagueCompetition id 集合」。
    ///
    /// 实测 2026-11-28：本档每帧都走 `sab_comps_live` 慢路径（快路径要求
    /// `cn_d1_competitions` 反查出来的那届 45 场没打完，本档反查结果已经结束），
    /// 慢路径要遍历**所有** LeagueCompetition 读 matches + standings，再对每一行
    /// `team_league`（~240 次 FFI）⇒ 实测每帧 94~220ms，是推档的最大单项。
    ///
    /// 赛季切换会**新建**一套容器记录 ⇒ id 集合必然变化 ⇒ 这条缓存自动失效。
    /// 不靠事件、不靠猜，用 id 集合本身当指纹。
    pub(crate) sab_cache: Option<(Vec<usize>, Option<SabComps>)>,
    /// 跨 tick 缓存的守卫：三个选中容器的 (45 场已打完, finalized)。
    ///
    /// `sab_comps_live` 的排名规则就是 `(finalized, 45场打完)`，所以这两项是
    /// 唯一能改变答案的单调量；id 集合 + 这 6 个布尔全对得上才复用旧答案。
    pub(crate) sab_guard: ([bool; 3], [bool; 3]),
    /// `maybe_swap_cup_fillers` 已确认「所有杯赛容器都开打了」时的
    /// `TournamentCompetition` id 集合。`editable` 是单调的（未开打→已开打），
    /// 所以只要 id 集合没变，这个判断就一直成立，可安全短路。
    pub(crate) swap_fillers_done: Option<Vec<usize>>,
    /// `maybe_write_challengers` 跨 tick 短路：所有挑战者杯容器都已有收工键时
    /// 记下的 `TournamentCompetition` id 集合（新容器/换季会变 id ⇒ 自动失效）。
    pub(crate) challengers_done: Option<Vec<usize>>,
    /// 历届 CN S 组容器（`sab_all_s_comps` 的结果）。
    ///
    /// 算一次要把**所有** LeagueCompetition 的 matches 读一遍（几十次 JSON 读），
    /// 而它每个 tick 都被 `maybe_fix_masters_cn` 用到 ⇒ 必须缓存。
    ///
    /// 守卫 = 当前 LeagueCompetition id 集合（赛季滚动/引擎新抽签都会改变它）。
    /// 结果一旦成立就**不会撤销**：容器不会再消失，`po_sids_{tag}` 也只在季末
    /// 布置季后赛时写入一次、之后不再变。所以 id 集合没变时复用是安全的。
    pub(crate) all_s_comps: Option<(Vec<usize>, Vec<usize>)>, // (guard ids, result)
    /// `find_champions_tournament` 结果缓存（Tournament 表在局内不变）。
    pub(crate) champions_tid: Option<Option<usize>>,
    /// `set_champions_bo` 已完成设定的 `(cid, group_len, ko_len)` 集合，避免每 tick 遍历 39 场比赛。
    pub(crate) champ_bo_done: HashSet<(usize, usize, usize)>,
    /// `maybe_rebalance_champions_groups` 已落锁或确认完成的 `cid` 集合。
    pub(crate) champ_rebalanced: HashSet<usize>,
    /// 单次全表扫描构建的队伍一队选手快照（供年总 16 强大名单与 AI 轮换 O(1) 复用，绝不按队重复全表扫描）。
    pub(crate) team_snaps: Option<HashMap<usize, TeamAthleteSnap>>,
    /// 非年总活跃期是否已确认 AI 归位且 `kpl_rot_board = v1\tnone`。
    pub(crate) rot_idle_cleaned: bool,
    /// 年总活跃期上一次同步时的 `(season_id, cid, played_matches)` 指纹。
    pub(crate) rot_synced_sig: Option<(usize, Option<usize>, usize)>,
    /// 跨 tick 缓存：存档是否装有 `kpl_real` 数据包（仅在换季/读档/联赛变更时作废）。
    pub(crate) kpl_pack_signal: Option<bool>,
    /// 跨 tick 缓存：联赛名 → League id（单季内恒定，换季/联赛写入时作废）。
    pub(crate) league_by_name: HashMap<String, Option<usize>>,
    /// 跨 tick 缓存：League id → region_id（单季内恒定，换季/联赛写入时作废）。
    pub(crate) league_region: HashMap<usize, Option<i64>>,
    /// `zero_ab_prizes` 是否已清零（仅在换季/读档时复位，免去每 tick 重复读联赛奖金表）。
    pub(crate) prizes_zeroed: bool,
    /// `Masters` 对应的 Tournament id 列表缓存（局内不变）。
    pub(crate) masters_tids: Option<Vec<usize>>,
    /// `maybe_fix_masters_cn` 跨 tick 短路：全部大师赛容器均已落锁时的 `tc_ids` 指纹。
    pub(crate) masters_done: Option<Vec<usize>>,
    /// `maybe_fix_autumn_cups` 跨 tick 短路：本季已处理或当前 `tc_ids` 尚无秋季容器时的 `(tag, tc_ids)` 指纹。
    pub(crate) autumn_checked: Option<(usize, Vec<usize>)>,
    /// `maybe_discard_extra_champions` 跨 tick 短路：多容器清理完成时的 `tc_ids` 指纹。
    pub(crate) discard_champ_done: Option<Vec<usize>>,
    /// `set_champions_bo` 跨 tick 短路：全部年总容器均已设置或已 finalize 时的 `tc_ids` 指纹。
    pub(crate) champ_bo_tc_done: Option<Vec<usize>>,
    /// `maybe_write_final16` 跨 tick 短路：等待资格赛/容器期间的 `(tag, tc_ids)` 指纹（比赛完结/换季即清）。
    pub(crate) final16_wait_sig: Option<(usize, Vec<usize>)>,
    /// 诊断存档键最近一次写入值的内存去重表，避免每 tick 无意义 `save_set_string` 标脏存档。
    pub(crate) last_diag: HashMap<String, String>,
    /// `guard_kpl_all_pro` 跨 tick 短路指纹：`(s_cid, a_cid, b_cid, stats_merged)`。
    pub(crate) all_pro_guarded_sig: Option<(usize, usize, usize, bool)>,
    /// `unify_cn_region` 跨 tick 短路标记（`TACJ` 已并入 `region 1`、`TACJ2` 保持 `region 5, div 0`）。
    pub(crate) cn_region_unified: bool,
}

#[derive(Clone, Default)]
pub(crate) struct TeamAthleteSnap {
    pub(crate) cands: Vec<RosterCand>,
    pub(crate) first_team_aids: Vec<usize>,
}

/// 按联赛 id 分好类的队伍表：(真 KPL 队, 其余队)，各自已排序。
pub(crate) fn league_team_table(
    ctx: &StableServerCtx<'_>,
) -> HashMap<usize, (Vec<usize>, Vec<usize>)> {
    if let Some(t) = lock_played().teams_by_league.clone() {
        return t;
    }
    let mut table: HashMap<usize, (Vec<usize>, Vec<usize>)> = HashMap::new();
    for t in ctx.record_ids(RecordKindV1::Team) {
        let Some(lid) = ctx
            .record_get_json(RecordKindV1::Team, t, "league_id")
            .and_then(|j| j.trim().parse::<usize>().ok())
        else {
            continue;
        };
        let real = seat_is_real(seat_of(ctx, t));
        let e = table.entry(lid).or_default();
        if real {
            e.0.push(t);
        } else {
            e.1.push(t);
        }
    }
    for (_lid, (real, other)) in table.iter_mut() {
        real.sort_unstable();
        other.sort_unstable();
    }
    lock_played().teams_by_league = Some(table.clone());
    table
}

/// 保底清空周期。
/// 只记 `true` 时，清空本身不会造成误判（下一次重新读而已），所以这个计时器
/// 唯一的职责就是兜住「Match id 被复用」——新赛季重建比赛记录时若 id 撞上
/// 上赛季某场「已打完」，缓存会把新比赛当成打完，进而错误触发轮次清零/重分组。
/// 正常路径靠 SeasonRollover 事件精确清空，这里按每 16 个 tick 兜一次底；
/// 代价摊薄下来每 tick 只有个位数次读取，值得。
/// 保底清空周期（原 16）。
///
/// 为什么要加大：2026-11-28 实测「推档慢」——每帧 `maybe_playoffs` 要判 90 场
/// （S/A 各 45）是否打完，而这些场次几天才变一次。16 帧就整表清空 ⇒ 推档时
/// 每 16 帧就有一次 90+ 次 FFI 的尖峰。
///
/// 安全性没有变差：正常路径靠 `MatchFinished` / `SeasonRollover` **精确**清空
/// （见 `after_management_tick`），这个计时器只是兜「Match id 被复用」的底。
/// 64 帧内撞上 id 复用的概率远低于「推档被拖慢」的代价。
pub(crate) const PLAYED_CACHE_MAX_TICKS: u32 = 64;

/// 清「哪些场打完了」的缓存（供单测验证 `done` 独立重置行为）。
#[cfg(test)]
pub(crate) fn played_cache_reset() {
    let mut c = lock_played();
    c.done.clear();
    c.ticks = 0;
}

/// 整份作废（含 `filler_ids` / `tier_enforced`）：只在**读档**和**赛季滚动**时用，
/// 那时队伍/联赛记录会被整批重建，之前缓存的 id 可能全部失效。
pub(crate) fn played_cache_full_reset() {
    *lock_played() = PlayedCache::default();
}

pub(crate) fn played_cache_age() {
    let mut c = lock_played();
    c.ticks = c.ticks.wrapping_add(1);
    if c.ticks >= PLAYED_CACHE_MAX_TICKS {
        c.done.clear();
        c.ticks = 0;
    }
}

/// 某个记录被改写后，把可能因此过期的缓存条目丢掉（只丢相关的，不清整张表——
/// 重分组/卡位赛那种连续写 15~30 场的循环里，整表清空等于没缓存）。
pub(crate) fn cache_invalidate(kind: RecordKindV1, id: usize) {
    let is_match = kind == RecordKindV1::Match;
    {
        let mut c = lock_tick();
        match kind {
            RecordKindV1::Match => {
                c.running.remove(&id);
                c.match_side.remove(&(id, false));
                c.match_side.remove(&(id, true));
                c.match_date.remove(&id);
            }
            RecordKindV1::LeagueCompetition => {
                c.comp_mids.remove(&id);
                // finalized / league_type 等字段会改变容器集合的派生结果
                c.cn_comps.clear();
                c.sab = None;
                c.sab_all = None;
            }
            RecordKindV1::Team => {
                c.team_name.remove(&id);
                c.team_league.remove(&id);
                c.team_logo.remove(&id);
                c.team_stadium.remove(&id);
                c.kpl_pack_signal = None;
                c.real_teams = None;
            }
            RecordKindV1::League => {
                c.comp_league_map = None;
                c.league_by_name.clear();
                c.cn_comps.clear();
                c.league_region.clear();
                c.kpl_pack_signal = None;
                c.sab = None;
                c.sab_all = None;
            }
            _ => {}
        }
    }
    // 「打完」缓存也一起丢掉：虽然没有代码直接写 running_state，但卡位赛会把
    // Match 收回 2099 孤儿区再重新用掉，宁可多读一次。两把锁分开拿，避免
    // 与 `is_played`（先 played 再 tick）形成相反的加锁顺序而互锁。
    if is_match {
        lock_played().done.remove(&id);
    } else if kind == RecordKindV1::League {
        let mut p = lock_played();
        p.league_by_name.clear();
        p.league_region.clear();
        p.kpl_pack_signal = None;
        p.prizes_zeroed = false;
        p.cn_region_unified = false;
    } else if kind == RecordKindV1::Tournament {
        lock_played().prizes_zeroed = false;
    } else if kind == RecordKindV1::Team {
        lock_played().kpl_pack_signal = None;
    }
}

/// 当 tick 缓存的 `LeagueCompetition` id 列表（单 tick 内复用，避免重复 FFI）。
pub(crate) fn league_comp_ids(ctx: &StableServerCtx<'_>) -> Vec<usize> {
    if let Some(v) = lock_tick().league_comp_ids.clone() {
        return v;
    }
    let v = ctx.record_ids(RecordKindV1::LeagueCompetition);
    lock_tick().league_comp_ids = Some(v.clone());
    v
}

/// 当 tick 缓存的 `TournamentCompetition` id 列表（单 tick 内多个杯赛函数共用）。
pub(crate) fn tour_comp_ids(ctx: &StableServerCtx<'_>) -> Vec<usize> {
    if let Some(v) = lock_tick().tour_comp_ids.clone() {
        return v;
    }
    let v = ctx.record_ids(RecordKindV1::TournamentCompetition);
    lock_tick().tour_comp_ids = Some(v.clone());
    v
}

/// 仅在诊断文案相对上次写入发生变化时才写存档键，彻底避免每 tick 标脏存档。
pub(crate) fn save_diag_if_changed(ctx: &mut StableServerCtx<'_>, key: &str, val: &str) {
    let same = lock_played()
        .last_diag
        .get(key)
        .map(String::as_str)
        == Some(val);
    if same {
        return;
    }
    if ctx.save_get_string(key).as_deref() != Some(val) {
        ctx.save_set_string(key, val);
    }
    lock_played()
        .last_diag
        .insert(key.to_string(), val.to_string());
}

// 所有写操作都走这三个包装：先让相关缓存失效再写，避免同 tick 内读到旧值。
pub(crate) fn rec_set_json(
    ctx: &mut StableServerCtx<'_>,
    kind: RecordKindV1,
    id: usize,
    path: &str,
    json: &str,
) -> bool {
    cache_invalidate(kind, id);
    ctx.record_set_json(kind, id, path, json)
}

pub(crate) fn rec_set_string(
    ctx: &mut StableServerCtx<'_>,
    kind: RecordKindV1,
    id: usize,
    path: &str,
    value: &str,
) -> bool {
    cache_invalidate(kind, id);
    ctx.record_set_string(kind, id, path, value)
}

pub(crate) fn rec_team_set_i64(ctx: &mut StableServerCtx<'_>, team_id: usize, path: &str, value: i64) -> bool {
    cache_invalidate(RecordKindV1::Team, team_id);
    ctx.team_set_i64(team_id, path, value)
}

/// 带缓存的 Match.running_state 读取。
pub(crate) fn match_running(ctx: &StableServerCtx<'_>, mid: usize) -> Option<String> {
    if let Some(v) = lock_tick().running.get(&mid).cloned() {
        return v;
    }
    let v = ctx.record_get_json(RecordKindV1::Match, mid, "running_state");
    lock_tick().running.insert(mid, v.clone());
    v
}

/// 「这场打完了吗」。跨 tick 只复用肯定的答案（见上面的铁律）。
///
/// 锁：这里从不先拿 played 再拿 tick —— 看缓存的两次加锁之间有语句边界，
/// 彼此不嵌套，所以同一时刻最多持有一把，不会与 `cache_invalidate` 形成环。
pub(crate) fn is_played(ctx: &StableServerCtx<'_>, mid: usize) -> bool {
    if lock_played().done.contains(&mid) {
        return true;
    }
    // 同一 tick 里 match_result 可能刚读过，先吃那份。
    let raw = lock_tick().running.get(&mid).cloned();
    let raw = match raw {
        Some(v) => v,
        None => {
            let v = ctx.record_get_json(RecordKindV1::Match, mid, "running_state");
            lock_tick().running.insert(mid, v.clone());
            v
        }
    };
    let played = raw.map(|s| s.contains("End")).unwrap_or(false);
    if played {
        lock_played().done.insert(mid);
    }
    played
}

