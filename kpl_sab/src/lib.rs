//! KPL SAB mod — phase 1: per-region player naming + ages + ability, TEAM-AWARE.
//!
//! Renames China-region athletes to real KPL names matched to their TEAM +
//! LANE, and sets ability stats. Only the listed starters/rotation get KPL
//! names — free agents, K甲 teams, and extra bench athletes keep their default
//! names (avoids duplicates / wrong-team assignments).

use mod_api_stable::{
    declare_stable_mod, LogLevel, ManagementEventKindV1, RecordKindV1, StableHost, StableMod,
    StableServerCtx, StableServerExtension,
};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};

static START_DONE: AtomicBool = AtomicBool::new(false);
static CURSOR: AtomicU64 = AtomicU64::new(0);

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
static TICK_CACHE: OnceLock<Mutex<TickCache>> = OnceLock::new();

fn tick_cache() -> &'static Mutex<TickCache> {
    TICK_CACHE.get_or_init(|| Mutex::new(TickCache::default()))
}

/// 拿缓存锁；毒化（别的线程 panic 过）时继续用里面的值，不要让整局游戏跟着炸。
fn lock_tick() -> std::sync::MutexGuard<'static, TickCache> {
    tick_cache().lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Default)]
struct TickCache {
    /// Match.running_state 原始 JSON（is_played / match_result 共用）。
    running: HashMap<usize, Option<String>>,
    /// Match.team1 / team2 的原始 JSON；bool = 是不是 team2。
    /// `match_team`（宽松解析）/ `po_team`（只认 Normal）/ `concrete_team` 共用。
    match_side: HashMap<(usize, bool), Option<String>>,
    match_date: HashMap<usize, String>,
    team_name: HashMap<usize, String>,
    team_league: HashMap<usize, Option<usize>>,
    comp_mids: HashMap<usize, Option<Vec<usize>>>,
    /// competition id → 所属联赛名（整张表一次建好，`Some` = 已建）。
    comp_league_map: Option<HashMap<usize, Option<String>>>,
    /// key = want_finalized
    cn_comps: HashMap<bool, Vec<usize>>,
    sab: Option<Option<SabComps>>,
    sab_all: Option<Option<SabComps>>,
    league_by_name: HashMap<String, Option<usize>>,
    real_teams: Option<Vec<usize>>,
}

fn cache_clear() {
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
static PLAYED_CACHE: OnceLock<Mutex<PlayedCache>> = OnceLock::new();

fn played_cache() -> &'static Mutex<PlayedCache> {
    PLAYED_CACHE.get_or_init(|| Mutex::new(PlayedCache::default()))
}

fn lock_played() -> MutexGuard<'static, PlayedCache> {
    played_cache().lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Default)]
struct PlayedCache {
    /// 只放「已打完」的 match id。
    done: HashSet<usize>,
    ticks: u32,
}

/// 保底清空周期。
/// 只记 `true` 时，清空本身不会造成误判（下一次重新读而已），所以这个计时器
/// 唯一的职责就是兜住「Match id 被复用」——新赛季重建比赛记录时若 id 撞上
/// 上赛季某场「已打完」，缓存会把新比赛当成打完，进而错误触发轮次清零/重分组。
/// 正常路径靠 SeasonRollover 事件精确清空，这里按每 16 个 tick 兜一次底；
/// 代价摊薄下来每 tick 只有个位数次读取，值得。
const PLAYED_CACHE_MAX_TICKS: u32 = 16;

fn played_cache_reset() {
    *lock_played() = PlayedCache::default();
}

fn played_cache_age() {
    let mut c = lock_played();
    c.ticks = c.ticks.wrapping_add(1);
    if c.ticks >= PLAYED_CACHE_MAX_TICKS {
        c.done.clear();
        c.ticks = 0;
    }
}

/// 某个记录被改写后，把可能因此过期的缓存条目丢掉（只丢相关的，不清整张表——
/// 重分组/卡位赛那种连续写 15~30 场的循环里，整表清空等于没缓存）。
fn cache_invalidate(kind: RecordKindV1, id: usize) {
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
                c.real_teams = None;
            }
            RecordKindV1::League => {
                c.comp_league_map = None;
                c.league_by_name.clear();
                c.cn_comps.clear();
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
    }
}

// 所有写操作都走这三个包装：先让相关缓存失效再写，避免同 tick 内读到旧值。
fn rec_set_json(
    ctx: &mut StableServerCtx<'_>,
    kind: RecordKindV1,
    id: usize,
    path: &str,
    json: &str,
) -> bool {
    cache_invalidate(kind, id);
    ctx.record_set_json(kind, id, path, json)
}

fn rec_set_string(
    ctx: &mut StableServerCtx<'_>,
    kind: RecordKindV1,
    id: usize,
    path: &str,
    value: &str,
) -> bool {
    cache_invalidate(kind, id);
    ctx.record_set_string(kind, id, path, value)
}

fn rec_team_set_i64(ctx: &mut StableServerCtx<'_>, team_id: usize, path: &str, value: i64) -> bool {
    cache_invalidate(RecordKindV1::Team, team_id);
    ctx.team_set_i64(team_id, path, value)
}

/// 带缓存的 Match.running_state 读取。
fn match_running(ctx: &StableServerCtx<'_>, mid: usize) -> Option<String> {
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
fn is_played(ctx: &StableServerCtx<'_>, mid: usize) -> bool {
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

// (name, age, ovr, potential)
//
// 名单沿用 KPL 官方 2026 大名单的选手（16 支 KPL 队 + KLG / 情久两支 K 甲队）。
// 名字和队伍归属固定不变；ovr / age 由 2023 春起至 2026 夏共十个赛季的官方数据
// 重算（数据取自 kpl.qq.com 自己的接口；2023 之前接口返回空）。
//
// 计分方式：
//   1. 每项指标在「同赛季 + 同分路」内取百分位，不让不同分路直接比；
//   2. 11 项指标按分路配权重：分均伤害 / 分均承伤 / 伤害占比 / 承伤占比 /
//      经济占比 / 参团率 / KDA / 胜率 / 每分钟击杀 / 英雄池 / 英雄胜率。
//      对抗路重承伤和参团，打野重节奏（参团 + 经济 + KDA），中路和发育路重输出，
//      游走重参团和承伤、几乎不看伤害，经济占比越低反而越好（让经济）；
//   3. 2025 及更早缺的分均伤害 / 分均承伤用「占比 × 该分路比值中位数」还原，
//      缺的胜率和英雄池用逐小局数据重建（已用 2026 官方值交叉验证 108/108 一致）；
//      赛季之间的占比口径差异按该季同分路均值对齐到 2026 夏；
//   4. 十个赛季按「近重远轻」（每往前一季约 ×0.85）× 登场局数加权合并；
//   5. 生涯荣誉以 30% 的权重并入综合分，按对数压缩（一诺归一为 1.0、
//      第二名约 0.78、零荣誉 0），避免漏掉「有冠但数据不亮」的一线选手：
//        · 各季官方 9 个榜单前五（MVP 次数 / 总击杀 / 总助攻 / 五杀 /
//          对位单杀 / 野怪击杀 / 中路游走 / 射手团战伤害 / 辅助开团）；
//        · 总决赛冠军首发五人（有分路就每路取出场最多的）；
//        · 总决赛 FMVP、赛季 MVP（官方公告，接口不提供，手工维护）；
//        · 世界冠军杯 / 挑战者杯（赛季接口不覆盖，夺冠当年出场 >= 20 局才计）；
//      赛事等级：年度总决赛 ×1.3，春季赛 / 夏季赛 ×1.0。
//   6. 综合分在分路内按排名映射成 64-93，再按总登场局数向中位收缩 ——
//      只打了几十局的不容易被小样本吹上去。
// 十个赛季一局未上的选手按替补 / 青训处理（62-68）。
//
// pot 是随机值（不是公式），只按年龄卡涨幅上限：年轻能涨得多、老将基本到顶。
type P = (&'static str, i64, i64, i64);

fn roster_for(team: &str) -> Option<[&'static [P]; 5]> {
    match team {
        "成都AG超玩会" => Some([
            &[("轩染", 21, 91, 99), ("陈穿", 21, 68, 79), ("北诗", 27, 67, 73)],
            &[("钟意", 21, 91, 99), ("染详", 19, 75, 76)],
            &[("长生", 22, 92, 99)],
            &[("一诺", 24, 90, 94), ("小麦", 21, 85, 88)],
            &[("大帅", 22, 91, 97), ("救赎", 24, 75, 75)],
        ]),
        "重庆狼队" => Some([
            &[("清清", 24, 92, 94), ("文涛", 20, 72, 93)],
            &[("皖皖", 21, 90, 99), ("小团", 18, 62, 67)],
            &[("紫幻", 22, 87, 90)],
            &[("道崽", 21, 90, 99), ("小叶", 18, 63, 85)],
            &[("信", 20, 88, 96), ("心决", 19, 66, 85)],
        ]),
        "武汉eStarPro" => Some([
            &[("浅风", 18, 77, 81), ("Fly", 25, 75, 86), ("海棠", 18, 68, 81)],
            &[("余忆", 23, 78, 91), ("小楼", 20, 72, 91)],
            &[("Ming", 23, 80, 88)],
            &[("鸣鸣", 20, 78, 94), ("亮宇", 20, 71, 88)],
            &[("小A", 25, 82, 85)],
        ]),
        "北京WB" => Some([
            &[("樱花", 20, 81, 94), ("梓墨", 22, 77, 93)],
            &[("暖阳", 24, 87, 87), ("安凉", 20, 84, 93), ("秋月", 19, 67, 86), ("青剑", 18, 65, 83)],
            &[("听悦", 21, 88, 99), ("果冻", 19, 80, 91)],
            &[("昭珏", 19, 82, 92), ("奕雨", 19, 81, 99)],
            &[("一笙", 24, 91, 99), ("阿豆", 28, 66, 68)],
        ]),
        "广州TTG" => Some([
            &[("萝卜", 20, 86, 99), ("小泽", 20, 76, 90)],
            &[("小胖", 22, 92, 99), ("佳心", 20, 70, 74)],
            &[("鹤辞", 21, 89, 91)],
            &[("小雪", 19, 91, 99), ("月月", 18, 62, 69)],
            &[("涵", 18, 87, 99)],
        ]),
        "佛山DRG" => Some([
            &[("花缘", 20, 88, 88)],
            &[("小小阳", 19, 82, 84)],
            &[("柚子", 20, 76, 99), ("早点", 22, 65, 69), ("花椒", 19, 65, 79)],
            &[("梦岚", 22, 84, 88)],
            &[("子阳", 25, 81, 88), ("呆呆", 21, 77, 86), ("源", 24, 65, 67)],
        ]),
        "苏州KSG" => Some([
            &[("无言", 19, 87, 99), ("绝境", 18, 76, 87)],
            &[("句号", 19, 87, 99), ("雨溪", 20, 65, 72)],
            &[("流浪", 21, 90, 99), ("小凡", 21, 76, 93)],
            &[("小屿", 18, 85, 95)],
            &[("晚星", 24, 81, 83), ("烈峰峰", 19, 75, 86)],
        ]),
        "济南RW侠" => Some([
            &[("归期", 21, 87, 99), ("牛牛", 21, 68, 91), ("剑樱", 19, 67, 76)],
            &[("今屿", 24, 78, 87)],
            &[("挽墨", 20, 78, 96)],
            &[("小俞", 21, 81, 99), ("佩恩", 23, 73, 89), ("铃离", 19, 62, 88)],
            &[("梦溪", 22, 88, 91)],
        ]),
        "上海EDG.M" => Some([
            &[("流星", 21, 84, 85)],
            &[("夏凌", 22, 85, 87)],
            &[("花卷", 25, 77, 81), ("橙果", 19, 66, 83), ("月秋", 20, 63, 78)],
            &[("风箫", 21, 85, 99), ("凌云", 19, 75, 79)],
            &[("小碎", 19, 85, 90), ("绝心", 20, 62, 85)],
        ]),
        "南通Hero久竞" => Some([
            &[("坦然", 22, 83, 99), ("晨沉", 18, 62, 70)],
            &[("落尘", 20, 83, 99)],
            &[("玖熙", 20, 82, 82), ("清弦", 18, 72, 92)],
            &[("Silver", 22, 81, 91), ("妖刀", 24, 79, 84)],
            &[("白清", 20, 79, 82), ("紫渊", 21, 79, 99)],
        ]),
        "深圳DYG" => Some([
            &[("小乐", 22, 71, 86), ("栋栋", 21, 62, 63)],
            &[("方羽", 18, 77, 84), ("小轩", 21, 76, 99)],
            &[("向鱼", 24, 81, 91)],
            &[("钎城", 24, 68, 68), ("秋源", 20, 63, 84)],
            &[("叶凡", 18, 78, 87), ("落空", 21, 73, 91)],
        ]),
        "北京JDG" => Some([
            &[("轻语", 21, 85, 95), ("光明", 18, 80, 99)],
            &[("无双", 21, 78, 98)],
            &[("清融", 22, 83, 85), ("昊昊", 19, 81, 90)],
            &[("小寒", 18, 77, 82), ("零栩", 23, 66, 69)],
            &[("无畏", 24, 86, 96), ("扩恬", 18, 64, 83)],
        ]),
        "杭州LGD.NBW" => Some([
            &[("小落", 21, 79, 86), ("花花", 20, 76, 92)],
            &[("米苏", 20, 81, 99), ("断雨", 19, 79, 83)],
            &[("九尾", 23, 79, 83), ("小名", 20, 65, 75)],
            &[("星尘", 19, 78, 78), ("小久", 22, 75, 83)],
            &[("小崽", 23, 74, 87), ("赤辰", 22, 73, 80)],
        ]),
        "上海RNG.M" => Some([
            &[("壶神", 20, 76, 76), ("小困", 19, 76, 92)],
            &[("航航", 18, 77, 87)],
            &[("雨空", 22, 77, 81)],
            &[("润润", 19, 72, 97)],
            &[("久酷", 26, 87, 97), ("极光", 22, 75, 88), ("涛", 21, 74, 74)],
        ]),
        "长沙TES.A" => Some([
            &[("无幻", 20, 88, 99)],
            &[("书源", 20, 86, 99)],
            &[("七", 20, 84, 86), ("景诗", 21, 70, 74), ("筱雨", 19, 62, 62)],
            &[("蓝桉", 21, 76, 85)],
            &[("帆帆", 25, 84, 85), ("玖欣", 22, 83, 93)],
        ]),
        "西安WE" => Some([
            &[("千云", 19, 78, 86), ("小度", 22, 70, 87), ("雨晨", 18, 65, 90)],
            &[("子意", 19, 79, 92), ("景云", 21, 78, 98)],
            &[("明崽", 23, 72, 81)],
            &[("绝意", 22, 88, 99)],
            &[("九幽", 20, 82, 82), ("小念", 25, 68, 75)],
        ]),
        "深圳KLG" => Some([
            &[("沐风", 22, 67, 84), ("阿泽", 20, 65, 87)],
            &[("夜未", 21, 63, 66)],
            &[("青崖", 21, 64, 70)],
            &[("白茶", 21, 62, 64)],
            &[("老白", 23, 67, 78), ("阿黎", 20, 64, 79)],
        ]),
        "桐乡情久" => Some([
            &[("小年", 21, 68, 90)],
            &[("云澈", 20, 64, 67)],
            &[("顾安", 22, 68, 86), ("青禾", 20, 64, 77)],
            &[("半暖", 21, 67, 87)],
            &[("拾光", 20, 63, 78)],
        ]),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug)]
enum Lane {
    Top,
    Jungle,
    Mid,
    Bottom,
    Support,
}

impl Lane {
    fn from_usize(i: usize) -> Lane {
        match i {
            0 => Lane::Top,
            1 => Lane::Jungle,
            2 => Lane::Mid,
            3 => Lane::Bottom,
            _ => Lane::Support,
        }
    }
    fn stat_path(self) -> &'static str {
        match self {
            Lane::Top => "stat.top",
            Lane::Jungle => "stat.jungle",
            Lane::Mid => "stat.mid",
            Lane::Bottom => "stat.bottom",
            Lane::Support => "stat.support",
        }
    }
    fn style(self) -> [(&'static str, i64); 12] {
        match self {
            Lane::Top => [
                ("aggressive", 70), ("concentration", 75), ("control_speed", 70),
                ("ego", 70), ("judgement", 82), ("last_hit", 75),
                ("mental", 75), ("order", 70), ("positioning", 75),
                ("roaming", 45), ("skill_avoid", 70), ("skill_hit", 70),
            ],
            Lane::Jungle => [
                ("aggressive", 85), ("concentration", 70), ("control_speed", 80),
                ("ego", 75), ("judgement", 85), ("last_hit", 70),
                ("mental", 70), ("order", 65), ("positioning", 70),
                ("roaming", 90), ("skill_avoid", 65), ("skill_hit", 75),
            ],
            Lane::Mid => [
                ("aggressive", 75), ("concentration", 75), ("control_speed", 75),
                ("ego", 75), ("judgement", 80), ("last_hit", 75),
                ("mental", 75), ("order", 65), ("positioning", 70),
                ("roaming", 70), ("skill_avoid", 78), ("skill_hit", 82),
            ],
            Lane::Bottom => [
                ("aggressive", 72), ("concentration", 80), ("control_speed", 75),
                ("ego", 70), ("judgement", 75), ("last_hit", 90),
                ("mental", 75), ("order", 65), ("positioning", 86),
                ("roaming", 40), ("skill_avoid", 70), ("skill_hit", 82),
            ],
            Lane::Support => [
                ("aggressive", 45), ("concentration", 75), ("control_speed", 65),
                ("ego", 60), ("judgement", 82), ("last_hit", 50),
                ("mental", 82), ("order", 90), ("positioning", 75),
                ("roaming", 75), ("skill_avoid", 82), ("skill_hit", 60),
            ],
        }
    }
}

fn lane_of(ctx: &StableServerCtx<'_>, id: usize) -> Lane {
    let (top, jg, mid, bot, sup) = (
        ctx.athlete_get_i64(id, "stat.top").unwrap_or(0),
        ctx.athlete_get_i64(id, "stat.jungle").unwrap_or(0),
        ctx.athlete_get_i64(id, "stat.mid").unwrap_or(0),
        ctx.athlete_get_i64(id, "stat.bottom").unwrap_or(0),
        ctx.athlete_get_i64(id, "stat.support").unwrap_or(0),
    );
    let mut l = Lane::Top;
    let mut v = top;
    if jg > v { l = Lane::Jungle; v = jg; }
    if mid > v { l = Lane::Mid; v = mid; }
    if bot > v { l = Lane::Bottom; v = bot; }
    if sup > v { l = Lane::Support; }
    l
}

fn team_name_of(ctx: &StableServerCtx<'_>, id: usize) -> Option<String> {
    ctx.record_get_json(RecordKindV1::Athlete, id, "contract.InContract.team_id")
        .and_then(|s| s.parse::<usize>().ok())
        .and_then(|tid| ctx.record_get_string(RecordKindV1::Team, tid, "name"))
}

/// 选手的真实成长上限。游戏里存在 `Athlete.hidden.potential`，训练成长和
/// 「成长可能性」评级都按它算；球探看到的 `potential_estimate_low/high` 只是
/// 侦察出来的区间，不动它，这样球探报告仍然是「区间」而不是精确值。
fn set_potential(ctx: &mut StableServerCtx<'_>, id: usize, pot: i64) {
    ctx.athlete_set_i64(id, "hidden.potential", pot);
}

/// 按分路模板算 12 项风格值，使游戏内 OVR 正好等于 `ovr`，同时保留分路特征。
///
/// 引擎的 OVR 定义（`athlete.i18n` 的 `stat.description.overall`）是「本模式用到的
/// 技能项平均值」，实测 = **(11 项风格值 + 主分路能力) ÷ 12**。
/// `ego` 不在其中（`stat.description.ego` 写明它不影响比赛、只影响 Squad Messenger），
/// 用户实测验证：大帅 91 分、写入的 11 项为 51/85/74/68/93/57/93/100/85/85/93/68 时，
/// 详情页显示 81 = (11 项之和 884 + 主分路 91) ÷ 12 —— 正好排除 ego。
///
/// 旧写法 `base * ovr / 80` 只在模板均值恰好 80 时成立，而五套模板的均值是 70.1-75.0，
/// 所以 91 分的游走写进去 11 项均值只有 79.3 → 详情页 81，比名单评分低 10 分；
/// 而且五个位置偏得不一样（对抗路/游走最亏），球员排序都会变。
///
/// 做法：以「模板值 − 11 项均值」为分路形状，整体平移到 ovr 上。高分选手
/// （比如 91 分的游走）如果整段平移会有多项撞到 100 上限、形状被压平，所以先
/// 按上下限反解一个收缩系数 `a`（尽量接近 1 = 尽量保留起伏），再补四舍五入零头。
/// 这样「指挥/判断/精神力高、单位击杀/侵略性低」的分路特征始终成立。
fn style_values(lane: Lane, ovr: i64) -> [(&'static str, i64); 12] {
    let base = lane.style();
    let mut out = base;
    let main: Vec<usize> = (0..base.len()).filter(|&i| base[i].0 != "ego").collect();
    let mean = main.iter().map(|&i| base[i].1 as f64).sum::<f64>() / main.len() as f64;
    let hi = main
        .iter()
        .map(|&i| base[i].1 as f64 - mean)
        .fold(f64::MIN, f64::max);
    let lo = main
        .iter()
        .map(|&i| base[i].1 as f64 - mean)
        .fold(f64::MAX, f64::min);
    let o = ovr as f64;
    let mut a = 1.0f64; // 收缩系数：保证最靠外的项不越过 0/100
    if hi > 0.0 {
        a = a.min((100.0 - o) / hi);
    }
    if lo < 0.0 {
        a = a.min(o / -lo);
    }
    a = a.max(0.0);
    for i in 0..base.len() {
        out[i].1 = ((o + a * (base[i].1 as f64 - mean)).round() as i64).clamp(0, 100);
    }
    // 补齐四舍五入 / 截断的零头：11 项之和必须等于 12×ovr − 主分路(=ovr)。
    // 优先动最靠近中心（离 ovr 最近）的项，形状几乎不受影响。
    let target = ovr * 12 - ovr;
    let mut sum: i64 = main.iter().map(|&i| out[i].1).sum();
    let mut order = main.clone();
    let mut guard = 0;
    while sum != target && guard < 4096 {
        guard += 1;
        let up = sum < target;
        order.sort_by_key(|&i| (out[i].1 - ovr).abs());
        let mut moved = false;
        for &i in &order {
            if sum == target {
                break;
            }
            let nv = out[i].1 + if up { 1 } else { -1 };
            // 不要为了凑数造出越界或把形状弄反
            if (0..=100).contains(&nv) {
                out[i].1 = nv;
                sum += if up { 1 } else { -1 };
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
    out
}

/// 把主分路能力设成 `ovr`，其余风格值由 [`style_values`] 给出。
/// `initial_stat.*` 也一起写，否则游戏里「当前」和「初始」会不一致。
fn set_stats(ctx: &mut StableServerCtx<'_>, id: usize, ovr: i64, lane: Lane) {
    ctx.athlete_set_i64(id, lane.stat_path(), ovr);
    let field = lane.stat_path().split('.').nth(1).unwrap();
    ctx.athlete_set_i64(id, &format!("initial_stat.{}", field), ovr);
    for (field, v) in style_values(lane, ovr) {
        ctx.athlete_set_i64(id, &format!("stat.{}", field), v);
        ctx.athlete_set_i64(id, &format!("initial_stat.{}", field), v);
    }
}

/// 五条分路 + 12 项风格值整块重写：主分路 = `ovr`，其余四条分路压到 `ovr-12`
/// （保证主位置 = 名单位置），风格值让详情页 OVR 正好等于 `ovr`。
fn write_role_stats(ctx: &mut StableServerCtx<'_>, id: usize, ovr: i64, li: usize) {
    let off = (ovr - 12).clamp(30, 90);
    let paths = [
        "stat.top",
        "stat.jungle",
        "stat.mid",
        "stat.bottom",
        "stat.support",
    ];
    for (k, p) in paths.iter().enumerate() {
        let cur = ctx.athlete_get_i64(id, p).unwrap_or(0);
        let v = if k == li { ovr } else { cur.min(off) };
        ctx.athlete_set_i64(id, p, v);
        let field = p.split('.').nth(1).unwrap();
        ctx.athlete_set_i64(id, &format!("initial_stat.{}", field), v);
    }
    for (field, v) in style_values(Lane::from_usize(li), ovr) {
        ctx.athlete_set_i64(id, &format!("stat.{}", field), v);
        ctx.athlete_set_i64(id, &format!("initial_stat.{}", field), v);
    }
}

fn apply(
    ctx: &mut StableServerCtx<'_>,
    id: usize,
    name: &str,
    age: i64,
    ovr: i64,
    pot: i64,
    lane: Lane,
) {
    rec_set_string(ctx, RecordKindV1::Athlete, id, "name", name);
    ctx.athlete_set_i64(id, "age", age);
    set_potential(ctx, id, pot);
    set_stats(ctx, id, ovr, lane);
}

/// 名单里的某个名字属于哪条分路 + 评分。
fn roster_lane_of(team: &str, name: &str) -> Option<(usize, i64)> {
    let r = roster_for(team)?;
    for (li, names) in r.iter().enumerate() {
        for &(n, _age, ovr, _pot) in names.iter() {
            if n == name {
                return Some((li, ovr));
            }
        }
    }
    None
}

fn rename_china(ctx: &mut StableServerCtx<'_>) {
    // v2：不再按 region_id==1 过滤。B 组的 6 支队（TACJ，region 5）是从原 JP
    // 联赛改名来的，v1 的 region 过滤把整队漏掉了 → 北京WB/重庆狼队等全是英文。
    // 判断改成「队名在 roster_for 里 + 名单里已经出现了哪些名字」，因此可以安全
    // 重跑：已经改过名的队 present 已满，不会出现「一个队两个轩染」。
    if ctx.save_get_string("rename_done_v2").as_deref() == Some("1") {
        return;
    }
    ctx.save_set_string("rename_done_v2", "1");

    // team -> Vec<(athlete_id, name, lane)>
    let mut by_team: HashMap<String, Vec<(usize, String, Lane)>> = HashMap::new();
    for id in ctx.record_ids(RecordKindV1::Athlete) {
        let Some(name) = ctx.record_get_string(RecordKindV1::Athlete, id, "name") else {
            continue;
        };
        let Some(t) = team_name_of(ctx, id) else { continue };
        if roster_for(&t).is_none() {
            continue;
        }
        by_team.entry(t).or_default().push((id, name, lane_of(ctx, id)));
    }

    // 每个队：先认已经改好的名字，再把缺的名单名分给英文默认名选手。
    // 遍历顺序固定成「队名 → athlete id」：HashMap 的随机顺序会让同一个
    // 名字在不同存档里落到不同选手身上，用户看到的就是「名单不固定」。
    let mut teams: Vec<(&String, &Vec<(usize, String, Lane)>)> = by_team.iter().collect();
    teams.sort_by(|a, b| a.0.cmp(b.0));
    for (team, athletes) in teams {
        let mut athletes = athletes.clone();
        athletes.sort_unstable_by_key(|(id, _, _)| *id);
        let Some(r) = roster_for(team) else { continue };
        let total: usize = r.iter().map(|x| x.len()).sum();
        let present: HashSet<String> = athletes
            .iter()
            .map(|(_, n, _)| n.clone())
            .filter(|n| roster_lane_of(team, n).is_some())
            .collect();
        if present.len() >= total {
            continue;
        }
        // 候选 = 名字不在名单里的选手（英文默认名 / 其他替补）。
        let cands: Vec<(usize, Lane)> = athletes
            .iter()
            .filter(|(_, n, _)| !present.contains(n))
            .map(|(id, _, lane)| (*id, *lane))
            .collect();
        // 缺的名单名（分路, 名字, 年龄, 评分, 潜力）。
        let mut missing: Vec<(usize, &'static str, i64, i64, i64)> = Vec::new();
        for (li, names) in r.iter().enumerate() {
            for &(n, a, o, p) in names.iter() {
                if !present.contains(n) {
                    missing.push((li, n, a, o, p));
                }
            }
        }
        let mut taken = vec![false; cands.len()];
        let mut todo: Vec<(usize, &'static str, i64, i64, i64)> = Vec::new();
        // 第一遍：同分路先配。
        for &(li, n, a, o, p) in &missing {
            let pos = cands
                .iter()
                .enumerate()
                .position(|(k, &(_, l))| !taken[k] && l as usize == li);
            match pos {
                Some(k) => {
                    taken[k] = true;
                    apply(ctx, cands[k].0, n, a, o, p, Lane::from_usize(li));
                }
                None => todo.push((li, n, a, o, p)),
            }
        }
        // 第二遍：剩下的名字给剩下的替补，并把他的分路统计改成名字对应的位置。
        for (li, n, a, o, p) in todo {
            let Some(k) = cands.iter().enumerate().position(|(k, _)| !taken[k]) else {
                break;
            };
            taken[k] = true;
            apply(ctx, cands[k].0, n, a, o, p, Lane::from_usize(li));
        }
    }
}

/// v2：把「名字对应的主分路」钉死。
/// v1 的 apply 只把目标分路设成评分，却没压低该选手原本的其他分路；如果原选手
/// 另一条分路更高，argmax 仍指向旧位置 → 名字和主要位置对不上（用户实测）。
/// 这里把目标分路 = 评分，其余四条压到评分以下，保证 argmax 一定对。
fn fix_roles(ctx: &mut StableServerCtx<'_>) {
    if ctx.save_get_string("rolefix_done_v3").as_deref() == Some("1") {
        return;
    }
    ctx.save_set_string("rolefix_done_v3", "1");
    for id in ctx.record_ids(RecordKindV1::Athlete) {
        let Some(name) = ctx.record_get_string(RecordKindV1::Athlete, id, "name") else {
            continue;
        };
        let Some(team) = team_name_of(ctx, id) else { continue };
        let Some((li, ovr)) = roster_lane_of(&team, &name) else {
            continue;
        };
        // 五条分路 + 12 项风格值整块按「名单分路」重写（v3：风格值改为
        // 以该分路模板为形状、均值 = ovr 的排布，详情页 OVR 才会等于名单评分）。
        write_role_stats(ctx, id, ovr, li);
    }
}

/// v3：18 支真队里名单之外的多余选手（原 JP 选手）统一改成 KPL 风格的
/// 中文名，**能力值完全不动**（用户要求保留 90–100 的高能力）。
/// 名字取一个固定的 KPL 风格名字池，全局去重（跳过存档里已有的名字）。
const BENCH_NAMES: &[&str] = &[
    "小义", "阿豆", "一晨", "北诗", "小新", "一曲", "梦客", "清枫", "蓝柚", "星宇",
    "沉舟", "明澈", "初晨", "花海", "清欢", "云中", "阿改", "汐音", "白羽", "青雉",
    "沐白", "苏烈", "长歌", "望月", "孤城", "南风", "北辰", "明眸", "赤霄", "流云",
    "沧海", "星野", "风起", "寒江", "白露", "惊鸿", "落霞", "逐月", "千寻", "云深",
    "无痕", "长夜", "青灯", "归鸿", "听风", "临渊", "白泽", "玄策", "墨白", "云鹤",
    "小北", "阿澈", "星痕", "木子", "小满", "青岚", "山鬼", "折扇", "南栀", "北柠",
    "青梧", "秋笙", "冬临", "春野", "夏至", "白芷", "朱砂", "青冥", "紫电", "惊蛰",
];

/// 18 支真队里名单之外的替补：统一改成低能力青训。
///
/// 用户反馈「开新档有些队多选手、有些队少选手」。真实原因是引擎按
/// `athlete_gen_setting.team_setting[team_level]` 生成名单时带了随机区间
/// （比如 L7 的 important=19/19、general=17-18、sub=15-16 都还有波动），
/// 而且 team_level 每支队不一样，所以人数和能力天然有差异——这一层数据和
/// 引擎都不归 mod 管（stable ABI 没有增删选手的接口）。mod 能做的是：让
/// **每支队每次开档都是同一批人、同一个顺序、同一套能力**。
///
/// 之前这里是遍历 `HashMap` 分配名字池，HashMap 的迭代顺序每次启动都不同，
/// 同一支队第二次开档拿到的替补名字就变了 —— 这就是「选手不固定」的来源。
/// 改成按 athlete id 排序后，分配结果与存档无关地固定下来。
fn rename_bench(ctx: &mut StableServerCtx<'_>) {
    if ctx.save_get_string("benchname_done_v4").as_deref() == Some("1") {
        return;
    }
    ctx.save_set_string("benchname_done_v4", "1");
    // 全局已用名字，避免和真名/其他队重复。
    let mut used: HashSet<String> = HashSet::new();
    for id in ctx.record_ids(RecordKindV1::Athlete) {
        if let Some(n) = ctx.record_get_string(RecordKindV1::Athlete, id, "name") {
            used.insert(n);
        }
    }
    let mut by_team: HashMap<String, Vec<(usize, String)>> = HashMap::new();
    for id in ctx.record_ids(RecordKindV1::Athlete) {
        let Some(name) = ctx.record_get_string(RecordKindV1::Athlete, id, "name") else {
            continue;
        };
        let Some(t) = team_name_of(ctx, id) else { continue };
        if roster_for(&t).is_none() {
            continue;
        }
        by_team.entry(t).or_default().push((id, name));
    }
    // 固定遍历顺序：队名按字典序、队内按 athlete id。否则 HashMap 的随机
    // 顺序会让名字池的分配结果每次开档都不一样。
    let mut teams: Vec<(&String, &Vec<(usize, String)>)> = by_team.iter().collect();
    teams.sort_by(|a, b| a.0.cmp(b.0));
    let mut next = 0usize;
    for (team, players) in teams {
        let mut players = players.clone();
        players.sort_unstable_by_key(|(id, _)| *id);
        for (id, name) in &players {
            // 名单里的真名选手不动。
            if roster_lane_of(team, name).is_some() {
                continue;
            }
            let mut picked: Option<&'static str> = None;
            while next < BENCH_NAMES.len() {
                let cand = BENCH_NAMES[next];
                next += 1;
                if !used.contains(cand) {
                    picked = Some(cand);
                    break;
                }
            }
            // 名字池用尽（正常不会）时退回队名+序号，保证唯一。
            let sub = match picked {
                Some(n) => n.to_string(),
                None => format!("{}青训{}", team, next),
            };
            used.insert(sub.clone());
            rec_set_string(ctx, RecordKindV1::Athlete, *id, "name", &sub);
            // 青训：能力和潜力都压到替补水平，避免一堆随机 90+ 的无名选手
            // 把数据集里的真人首发挤到替补席。
            make_trainee(ctx, *id);
        }
    }
}

/// 把一名「名单外的多余选手」改成低能力青训：能力 42-56、潜力 55-80、
/// 年龄 18-23。上限压在 56，保证名单里的真人（最低也 63）永远排在青训前面，
/// 不会出现「无名替补把明星挤到板凳」。
/// 数值全部由 athlete id 派生，不用随机数，所以每次开档同一个人拿到同一组值。
fn make_trainee(ctx: &mut StableServerCtx<'_>, id: usize) {
    let h = (id as u64)
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    let pick = |n: u64, salt: u64| -> i64 {
        let x = h.rotate_left((salt % 63) as u32) ^ salt.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        (x % n) as i64
    };
    let ovr = 42 + pick(15, 1); // 42-56
    let pot = (ovr + 6 + pick(20, 2)).min(80); // 上限 80
    let age = 18 + pick(6, 3); // 18-23
    ctx.athlete_set_i64(id, "age", age);
    set_potential(ctx, id, pot);
    // 青训保留引擎随机到的分路；五条分路 + 风格值整体按该分路重写，
    // 详情页 OVR 才会等于这里的 ovr（其余四条分路压到 ovr-12）。
    let li = match lane_of(ctx, id) {
        Lane::Top => 0,
        Lane::Jungle => 1,
        Lane::Mid => 2,
        Lane::Bottom => 3,
        Lane::Support => 4,
    };
    write_role_stats(ctx, id, ovr, li);
}

/// v4：中国赛区（region 1/5）里所有还没换成中文名的选手——K 甲、青训队、
/// 没进 roster_for 名单的二队/挂名队，以及中国赛区的自由球员——统一改成
/// KPL 风格中文名。只改 name，年龄和能力值完全不动。
///
/// 名字是人工挑的 KPL 风格 ID（不是随机拼字），按诗意/武侠/职业选手常见
/// 风格分组；不足时才会复用名单外的现有名字。
const CN_NAMES: &[&str] = &[
    // 常见 KPL 风格 / 现有替补名池
    "小义", "阿豆", "一晨", "北诗", "小新", "一曲", "梦客", "清枫", "蓝柚", "星宇",
    "沉舟", "明澈", "初晨", "花海", "清欢", "云中", "阿改", "汐音", "白羽", "青雉",
    "沐白", "苏烈", "长歌", "望月", "孤城", "南风", "北辰", "明眸", "赤霄", "流云",
    "星野", "风起", "寒江", "白露", "惊鸿", "落霞", "逐月", "千寻", "云深", "长夜",
    "青灯", "归鸿", "听风", "临渊", "白泽", "玄策", "墨白", "云鹤", "小北", "阿澈",
    "星痕", "木子", "小满", "青岚", "山鬼", "折扇", "南栀", "北柠", "青梧", "秋笙",
    "冬临", "春野", "夏至", "白芷", "朱砂", "青冥", "紫电", "惊蛰",
    // 职业选手感
    "一诺", "暖阳", "清融", "梦泪", "猫神", "飞牛", "老帅", "无痕", "阿泰", "伪装",
    "兰息", "纵情", "爱思", "笑影", "啊泽", "子阳", "天赐",
    // 诗意 / 自然
    "月白", "星河", "云澈", "风隐", "雨墨", "雷泽", "光影", "梦岚", "夜北", "晨星",
    "夕颜", "东篱", "西洲", "白鹿", "金戈", "木棉", "水镜", "火舞", "河图", "海晏",
    "江离", "川野", "林深", "森屿", "石青", "岩松", "冰河", "雪见", "霜降", "露白",
    "秋分", "初雪", "离歌", "安澜", "宁远", "远山", "高歌", "飞白", "翔空", "潜龙",
    "渊明", "虎啸", "狼影", "鹰扬", "龙渊", "凤鸣", "麟角", "羽衣", "翼展", "刃心",
    "剑影", "弓弦", "弦歌", "书白", "墨染", "画卷", "琴心", "棋魂", "酒仙", "茶烟",
    "花间", "叶落", "尘白", "沙洲", "明镜", "暗影", "浊酒", "清酒", "长明", "初岚",
    "秋白", "夏禾", "春水", "冬阳", "南星", "西风", "东君", "云舟", "星阑", "月蚀",
    "霜华", "雪落", "雨眠", "风眠", "云眠", "星眠", "花眠", "竹影", "梅香", "兰亭",
    "菊隐", "松间", "月下", "江畔", "山间", "云间", "水间", "林间", "石间", "溪云",
    "溪风", "溪月", "溪桥", "溪谷", "青衫", "白衣", "素衣", "玄衣", "绛衣", "墨衣",
    "青锋", "白刃", "玄铁", "赤焰", "紫焰", "金鳞", "银翼", "铜戈", "玉衡", "玉京",
    "玉楼", "玉川", "玉山", "玉门", "玉关", "玉龙", "星辰", "星尘", "月光", "月影",
    "日出", "日落", "云开", "云起", "云落", "风吟", "雨落", "雨霖", "雷鸣", "闪电",
    "光年", "梦回", "梦境", "夜行", "夜色", "晨光", "晨雾", "夕阳", "夕照", "北风",
    "东风", "青云", "青空", "青石", "白霜", "白夜", "白雪", "黑曜", "赤瞳", "紫瞳",
    "金瞳", "木叶", "水月", "火影", "山岚", "河洛", "海潮", "江湖", "川流", "林海",
    "森罗", "石破", "岩心", "冰封", "雪原", "霜寒", "露华", "秋月", "春雷", "夏雨",
    "冬雪", "初阳", "末夏", "离火", "归云", "安歌", "宁川", "远航", "高远", "飞扬",
    "翔宇", "潜行", "渊海", "虎牙", "狼牙", "鹰眼", "龙牙", "凤羽", "麟羽", "羽林",
    "翼风", "刃影", "锋刃", "剑心", "刀锋", "弦月", "歌行", "舞月", "书行", "墨行",
    "画影", "琴音", "棋局", "酒歌", "茶语", "花影", "叶影", "果心", "尘缘", "沙影",
    "涯月", "明川", "暗川", "清川", "浊川", "重山", "轻舟", "疾风", "徐行", "静水",
    "动雷", "守月", "攻玉", "念川", "忘川", "知秋", "行舟", "言川", "默然", "笑川",
    "悲歌", "欢颜",
    // 三字 ID
    "玉麒麟", "云中鹤", "月中仙", "山中客", "海上花", "天涯客", "江湖客", "故人归",
    "少年游", "长安客", "洛阳花", "听雨轩", "望江楼", "踏雪行", "逐月者", "摘星人",
    "揽星河", "饮风尘", "醉清风", "笑红尘", "步青云", "渡星河", "观沧海", "问苍穹",
    "斩长空", "破晓时", "归途远", "流光转", "浮生梦", "半盏茶", "一壶酒", "半卷书",
    "三尺剑", "七弦琴", "九万里", "千山雪", "万重山",
    // 单字 ID
    "信", "涛", "涵", "泽", "煜", "焱", "淼", "磊", "骏", "逸", "骐", "骥", "熠",
    "昊", "晟", "睿", "骁", "野", "默", "岚",
    // 扩充池：中国赛区每赛季都会新生成选手，名字要留足余量（防止池子取空）。
    "白虹", "紫陌", "丹青", "碧落", "苍穹", "九霄", "八荒", "四野", "孤舟", "寒霜",
    "冷月", "残阳", "暮雪", "烟雨", "雾隐", "霜刃", "雪刃", "风刃", "雷刃", "月刃",
    "星刃", "云刃", "墨刃", "银月", "金乌", "玉兔", "赤乌", "白驹", "青骢", "绝影",
    "飞电", "追风", "逐日", "踏浪", "破浪", "问剑", "试剑", "藏剑", "出鞘", "归鞘",
    "寒锋", "冷锋", "秋声", "春声", "夏声", "山月", "江月", "海月", "湖月", "竹月",
    "梅月", "松月", "柳月", "枫月", "桐月", "荷月", "桂月", "桃月", "杏月", "听雨",
    "听雪", "听海", "听松", "听潮", "观海", "观星", "观月", "望云", "望海", "望山",
    "望川", "清风", "清潭", "清溪", "清源", "清野", "清秋", "清霜", "清影", "墨池",
    "墨轩", "墨客", "墨言", "墨语", "书客", "书童", "书剑", "书语", "琴客", "琴语",
    "琴川", "棋客", "棋语", "酒客", "茶客", "花客", "花仙", "花匠", "叶舟", "叶语",
    "云客", "云生", "云舒", "云卷", "云台", "云阙", "云泽", "云海", "云岭", "云峰",
    "云涛", "星客", "星语", "星穹", "星轨", "星海", "星洲", "星落", "星沉", "月客",
    "月语", "月华", "月泉", "月台", "月阙", "月舟", "风客", "风语", "风谷", "风岭",
    "风铃", "雨客", "雨声", "雨竹", "雨荷", "雨桐", "雷声", "雪客", "雪声", "雪松",
    "雪梅", "雪竹", "霜客", "霜月", "秋客", "秋雨", "秋风", "秋叶", "秋山", "秋江",
    "春山", "春江", "春雪", "夏风", "夏荷", "冬梅", "冬青", "冬至", "夏夜", "春夜",
    "秋夜", "冬夜", "南山", "北山", "东林", "西林", "南江", "北江", "白鹤", "青鸾",
    "朱雀", "玄武", "青龙", "白虎", "麒麟", "凤凰", "鲲鹏", "貔貅", "墨羽", "玄羽",
    "青羽", "金羽", "银羽", "紫羽", "赤羽", "黑羽", "霜羽", "雪羽", "剑客", "刀客",
    "弓客", "枪客", "拳客", "影客", "刃客", "弦客", "歌客", "舞客", "月神", "星神",
    "风神", "雨神", "雷神", "雪神", "霜神", "云神", "山神", "海神", "云歌", "月歌",
    "星歌", "风歌", "雨歌", "雪歌", "竹歌", "梅歌", "兰歌", "菊歌",
];

fn cn_name_pool() -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    for n in CN_NAMES {
        if seen.insert(n) {
            v.push((*n).to_string());
        }
    }
    v
}

/// 1.1.0 早期版本用「姓 + 名」随机拼出的名字（陈影、王电之类）。
/// 这些名字已经在一些存档里了，再跑一遍时要把它们也换成新名字池。
fn is_legacy_generated(name: &str) -> bool {
    let mut it = name.chars();
    let (Some(a), Some(b), None) = (it.next(), it.next(), it.next()) else {
        return false;
    };
    const S: &str = "陈林王李张刘黄吴徐孙胡朱高罗郑梁谢宋唐许韩冯邓曹彭曾肖田董袁潘于蒋蔡余杜叶程苏魏";
    const G: &str = "一三小子天月星云风雨雷电光影梦夜晨夕南北东西青白黑赤紫金木水火土山河海江川林森石岩冰雪霜露秋春夏冬初末离归安宁远高飞翔潜渊虎狼鹰龙凤麟羽翼刃锋剑刀弓弦歌舞书墨画琴棋酒茶花叶果尘沙涯角明暗清浊重轻疾徐静动守攻念忘知行言默笑哭悲欢";
    S.contains(a) && G.contains(b)
}

/// 从 `soloranks` JSON 里取第一个 `region_id`（0 韩国 / 1 中国 / 2 欧洲 /
/// 3 北美 / 4 南美 / 5 日本）。
fn solo_region(j: &str) -> Option<i64> {
    let pat = "\"region_id\":";
    let i = j.find(pat)? + pat.len();
    let rest = &j[i..];
    let end = rest
        .find(|c: char| c == ',' || c == '}' || c == ']')
        .unwrap_or(rest.len());
    rest[..end].trim().parse().ok()
}

/// League id -> region id.
fn league_regions(ctx: &mut StableServerCtx<'_>) -> HashMap<usize, i64> {
    let mut m = HashMap::new();
    for lid in ctx.record_ids(RecordKindV1::League) {
        if let Some(r) = ctx
            .record_get_json(RecordKindV1::League, lid, "region_id")
            .and_then(|s| s.parse::<i64>().ok())
        {
            m.insert(lid, r);
        }
    }
    m
}

/// 预扫描所有 Team：team_id -> Some((是否中国赛区, 队名))。
/// 一次 O(队伍数) 的读取，替代每个选手各查两遍 Team 记录。
fn cn_team_table(
    ctx: &StableServerCtx<'_>,
    lg: &HashMap<usize, i64>,
) -> HashMap<usize, Option<(bool, String)>> {
    let mut m = HashMap::new();
    for tid in ctx.record_ids(RecordKindV1::Team) {
        let entry = ctx
            .record_get_json(RecordKindV1::Team, tid, "league_id")
            .and_then(|s| s.parse::<usize>().ok())
            .and_then(|lid| lg.get(&lid).copied())
            .map(|region| {
                let name = ctx
                    .record_get_string(RecordKindV1::Team, tid, "name")
                    .unwrap_or_default();
                (region == 1 || region == 5, name)
            });
        m.insert(tid, entry);
    }
    m
}

/// 中国赛区归属：`None` = 不是中国赛区；`Some("")` = 中国赛区的自由球员；
/// `Some(队名)` = 中国赛区某支队伍的选手。region 1 = 中国，region 5 = 原日本
/// 赛区（本 mod 里被改成了 B 组 / K 甲）。
fn cn_team_of(
    ctx: &StableServerCtx<'_>,
    teams: &HashMap<usize, Option<(bool, String)>>,
    id: usize,
) -> Option<String> {
    let tid = ctx
        .record_get_json(RecordKindV1::Athlete, id, "contract.InContract.team_id")
        .and_then(|s| s.parse::<usize>().ok());
    match tid {
        Some(tid) => {
            let (in_cn, name) = teams.get(&tid)?.as_ref()?;
            in_cn.then(|| name.clone())
        }
        // 自由球员没有球队，用 Solo Rank 所在赛区判断是不是中国赛区。
        None => {
            let ranks = ctx
                .record_get_json(RecordKindV1::Athlete, id, "soloranks")
                .unwrap_or_default();
            if matches!(solo_region(&ranks), Some(1) | Some(5)) {
                Some(String::new())
            } else {
                None
            }
        }
    }
}

fn rename_cn_all(ctx: &mut StableServerCtx<'_>) {
    // 每次开服 / 每个管理事件都跑一遍：新生成的选手也会被换成中文名。
    // 顺带做一次全局查重：中国赛区里重名的选手，后出现的会改名，保证不重名。
    // 已经是唯一中文名的会保持原样，所以重复执行是安全的。
    //
    // 一次全量扫描 = 每个选手 1~3 次 record_get_json（名字 + 所属队 + 自由球员
    // 还要读 soloranks），几百名选手就是上千次 FFI。转会期里 TransferCompleted
    // 事件是成批来的，所以调用方（after_management_tick）把这件事合并成
    // 「事件循环结束后跑一次」—— 不是跑到一半就跳过，那样会漏掉同 tick 里
    // 后面才完成转会的选手。
    let lg_region = league_regions(ctx);
    let teams = cn_team_table(ctx, &lg_region);
    let curated: HashSet<&str> = CN_NAMES.iter().copied().collect();

    struct Row {
        id: usize,
        name: String,
        prio: u8,
    }

    let mut ids: Vec<usize> = ctx.record_ids(RecordKindV1::Athlete);
    ids.sort_unstable();

    // 非中国赛区的名字直接占位，保证改出来的名字和他们不重。
    let mut kept: HashSet<String> = HashSet::new();
    let mut rows: Vec<Row> = Vec::new();

    for id in ids {
        let Some(name) = ctx.record_get_string(RecordKindV1::Athlete, id, "name") else {
            continue;
        };
        let Some(team) = cn_team_of(ctx, &teams, id) else {
            kept.insert(name);
            continue;
        };
        // roster_for 里的真实 KPL 名字（如 "Ming" / "小A"）永远保留。
        let real_roster = !team.is_empty() && roster_lane_of(&team, &name).is_some();
        let english = name.chars().any(|c| c.is_ascii_alphabetic());
        let legacy = !english && !curated.contains(name.as_str()) && is_legacy_generated(&name);
        // 优先级：真实名单名 > 现成中文名 > 名字池里的名字 > 英文 / 旧随机名。
        // 重名时优先级低的那个改名，真名永远保留。
        let prio = if real_roster {
            0
        } else if english || legacy {
            3
        } else if curated.contains(name.as_str()) {
            1
        } else {
            2
        };
        rows.push(Row { id, name, prio });
    }

    rows.sort_by(|a, b| (a.prio, a.id).cmp(&(b.prio, b.id)));

    // 按优先级占名；需要改名的（英文 / 旧随机名）或重名的排队重新取名。
    let mut to_rename: Vec<usize> = Vec::new();
    for r in &rows {
        if r.prio == 0 {
            kept.insert(r.name.clone());
        } else if r.prio >= 3 || kept.contains(&r.name) {
            to_rename.push(r.id);
        } else {
            kept.insert(r.name.clone());
        }
    }

    let mut pool = cn_name_pool()
        .into_iter()
        .filter(|n| !kept.contains(n))
        .collect::<Vec<_>>()
        .into_iter();
    for id in to_rename {
        let Some(next_name) = pool.next() else { break };
        kept.insert(next_name.clone());
        rec_set_string(ctx, RecordKindV1::Athlete, id, "name", &next_name);
    }
}

fn parse_ids(json: &str) -> Vec<usize> {
    json.split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse::<usize>().ok())
        .collect()
}

/// Set BO5 (need_win=3) for league regular matches and BO7 (need_win=4) for playoffs.
fn set_bo(ctx: &mut StableServerCtx<'_>) {
    for cid in ctx.record_ids(RecordKindV1::LeagueCompetition) {
        if let Some(m) = ctx.record_get_json(RecordKindV1::LeagueCompetition, cid, "matches") {
            for mid in parse_ids(&m) {
                set_need_win(ctx, mid, "3");
            }
        }
        if let Some(p) = ctx.record_get_json(RecordKindV1::LeagueCompetition, cid, "playoffs") {
            for mid in parse_ids(&p) {
                set_need_win(ctx, mid, "4");
            }
        }
    }
}

/// 只在值确实不同时写，避免每次读档把所有比赛记录都标脏。
fn set_need_win(ctx: &mut StableServerCtx<'_>, mid: usize, want: &str) {
    let cur = ctx
        .record_get_json(RecordKindV1::Match, mid, "need_win")
        .unwrap_or_default();
    if cur.trim() != want {
        rec_set_json(ctx, RecordKindV1::Match, mid, "need_win", want);
    }
}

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
struct StandRow {
    team: usize,
    win: i64,
    lose: i64,
    set_win: i64,
    set_lose: i64,
}

/// 取 JSON 对象里某个整数字段，例如 `{"win":3}` 里取 "win"。
fn field_i64(obj: &str, key: &str) -> Option<i64> {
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
fn parse_standings(json: &str) -> Vec<StandRow> {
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
fn cn_d1_comps(ctx: &StableServerCtx<'_>, want_finalized: bool) -> Vec<usize> {
    if let Some(v) = lock_tick().cn_comps.get(&want_finalized).cloned() {
        return v;
    }
    let v = cn_d1_comps_uncached(ctx, want_finalized);
    lock_tick().cn_comps.insert(want_finalized, v.clone());
    v
}

fn cn_d1_comps_uncached(ctx: &StableServerCtx<'_>, want_finalized: bool) -> Vec<usize> {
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
fn cn_d1_competitions(ctx: &StableServerCtx<'_>) -> Vec<usize> {
    cn_d1_comps(ctx, false)
}

/// 单循环：把 LeagueCompetition 的 matches 从双循环砍成单循环（前 N*(N-1)/2 场）。
/// 10 队联赛双循环 90 场 → 45 场（9 轮）。
/// 幂等：只在 matches 仍长于单循环时砍，否则跳过。旧版是「每次砍半」，
/// on_server_start + 多次 SeasonRollover 反复触发 → 90→45→22→11→5→2，赛季只剩两场。
fn make_single_rr(ctx: &mut StableServerCtx<'_>) {
    let mut max_rounds = 0usize;
    for cid in ctx.record_ids(RecordKindV1::LeagueCompetition) {
        let Some(matches) = ctx.record_get_json(RecordKindV1::LeagueCompetition, cid, "matches") else {
            continue;
        };
        let ids = parse_ids(&matches);
        if ids.is_empty() {
            continue;
        }
        // 队伍数 N = standings 的键数（正常 10 队 → 10）。
        // ⚠️ SAB 的积分表会被 mod 缩成 6 真队，此时 N=6，不能再按 N 算单循环
        // （6 队只有 15 场，会把 45 场砍成 15 场）。改成「只有长度正好等于
        // N*(N-1) 的双循环才裁」，且裁到一半（90 → 45）；已经是 45/49 的跳过。
        let n = ctx
            .record_get_json(RecordKindV1::LeagueCompetition, cid, "standings")
            .map(|s| parse_standings(&s).len())
            .unwrap_or(0);
        if n < 2 {
            continue;
        }
        max_rounds = max_rounds.max(n - 1); // 10 队 → 9 轮
        let double_rr = n * (n - 1);
        if ids.len() != double_rr || ids.len() <= 45 {
            continue; // 已是单循环（45）/ 附加卡位赛（>45）或不是双循环：不动
        }
        let single_rr = ids.len() / 2;
        let json = format!(
            "[{}]",
            ids[..single_rr].iter().map(|x| x.to_string()).collect::<Vec<_>>().join(",")
        );
        rec_set_json(ctx, RecordKindV1::LeagueCompetition, cid, "matches", &json);
        // 新砍掉的 return-leg match 改到 2099-12-31（未来）：清幽灵轮 + 让引擎永不把它
        // 当「due」的过去赛程。⚠️ 之前错设成 2000-01-01（过去），引擎会把 540 个过去日期的
        // 孤儿当欠赛一格格补打，卡在同一天打不同队。
        for &mid in &ids[single_rr..] {
            rec_set_string(ctx, RecordKindV1::Match, mid, "date", "2099-12-31T00:00:00");
        }
    }
    if max_rounds >= 2 {
        // 全局 YearSchedule 是所有 10 队联赛共用的：SAB 的积分表被缩成 6 队后
        // 不能再从它推轮数（否则会把全局日历裁到 5 轮）。固定按 10 队 = 9 轮。
        trim_year_schedule(ctx, max_rounds.max(9));
    }
    heal_orphan_dates(ctx);
}

/// 自愈：把所有 date 以 "2000-" 开头的 Match（之前被错设成 2000-01-01 的孤儿）改回
/// 2099-12-31。合法比赛日期都在 2026+，不存在 2000 年的，所以只精确匹配这个错值，
/// 不会误伤杯赛/季后赛/练习赛等其他 Match 记录。
fn heal_orphan_dates(ctx: &mut StableServerCtx<'_>) {
    for mid in ctx.record_ids(RecordKindV1::Match) {
        if match_date(ctx, mid).starts_with("2000-") {
            rec_set_string(ctx, RecordKindV1::Match, mid, "date", "2099-12-31T00:00:00");
        }
    }
}

/// 裁掉 YearSchedule 里超出单循环轮数的 LeagueMatch 事件（10 队单循环 9 轮 = round 0..8，
/// 删掉 round >= 9 的 9..17）。matches 砍到 45 后 YearSchedule 仍写 18 轮，实测引擎对 round >= 9
/// 的事件是「跳过不扣分」（不崩），但日历上会空转 9 轮。这里把整条
/// `[日期,{"LeagueMatch":{"index":N,"round":R}}]` 删掉，让日历和 matches 一致。幂等：删过一次后没得删。
fn trim_year_schedule(ctx: &mut StableServerCtx<'_>, keep_rounds: usize) {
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
fn comp_league_name(ctx: &StableServerCtx<'_>, cid: usize) -> Option<String> {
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

fn team_name(ctx: &StableServerCtx<'_>, tid: usize) -> String {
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
fn team_league(ctx: &StableServerCtx<'_>, t: usize) -> Option<usize> {
    if let Some(v) = lock_tick().team_league.get(&t).copied() {
        return v;
    }
    let v = ctx
        .record_get_json(RecordKindV1::Team, t, "league_id")
        .and_then(|s| s.trim().parse::<usize>().ok());
    lock_tick().team_league.insert(t, v);
    v
}

// ============================ 内存扫描：国际杯种子分配表 ============================
// 引擎抽国际杯时从 world+0x169a8 的 Vec<InternationalSeedAllocation> 读种子槽：
// 结构体 0x58 字节，+0x00/+0x18/+0x30 是三组 {cap,ptr,len}，+0x48 赛区，+0x50 赛事类型。
// 每个槽 = 24 字节 {联赛键, 名次基准, ...}。池子长度不是 4 的倍数就会在
// tournament.rs:1494 越界崩。稳定 SDK 不暴露 world，只能直接扫本进程堆内存找出这张表，
// 确认到底哪些赛区/名次没取到队伍。
mod seedscan {

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut core::ffi::c_void;
        fn ReadProcessMemory(
            h_process: *mut core::ffi::c_void,
            base: *const core::ffi::c_void,
            buf: *mut core::ffi::c_void,
            size: usize,
            read: *mut usize,
        ) -> i32;
    }


    /// 读本进程内存；失败返回 false（ReadProcessMemory 不会抛异常）。
    pub fn rpm(addr: usize, dst: &mut [u8]) -> bool {
        if dst.is_empty() {
            return true;
        }
        if addr < 0x10000 {
            return false;
        }
        let mut got = 0usize;
        let ok = unsafe {
            ReadProcessMemory(
                GetCurrentProcess(),
                addr as *const core::ffi::c_void,
                dst.as_mut_ptr() as *mut core::ffi::c_void,
                dst.len(),
                &mut got,
            )
        };
        ok != 0 && got == dst.len()
    }


    pub fn rdu64(addr: usize) -> Option<u64> {
        let mut b = [0u8; 8];
        if rpm(addr, &mut b) {
            Some(u64::from_le_bytes(b))
        } else {
            None
        }
    }

    pub fn rdu8(addr: usize) -> Option<u8> {
        let mut b = [0u8; 1];
        if rpm(addr, &mut b) {
            Some(b[0])
        } else {
            None
        }
    }

}

// ============================ 国际杯种子表修正 ============================
// 5/4 国际杯抽签崩在 tournament.rs（种子池最后一个 pot 只有 2 队，回溯分配器
// 仍按 4 个槽位写下标 → 越界）。种子分配表在 world 里，稳定 SDK 不暴露，只能
// 从 host state 指针直接读/改（全部走 ReadProcessMemory，失败不抛异常）。
//
// ⚠️ 2026-10-25 崩溃复发（0.6.5 用户 + 本机 10-21 更新到 build 26099334）。
// 两个独立的原因，都已修：
//
// ① **B 组 playoff 槽补得太晚**（0.6.5 上就是这个，与版本无关，是主因）：
//    `maybe_playoffs` 之前在同一次调用里「先把 B 的 playoffs 清空 → 16 场打完
//    就强制 finalize A/B」，而补槽的 `maybe_fill_b_playoffs` 依赖 `sab_comps`
//    （只看**未 finalize** 的容器）—— B 一旦被标成 finalized 就再也补不上。
//    结果 B 组带着空 playoffs 去算名次，1-6 名全取不到 ⇒ CN/TACJ 赛区在东区
//    申请的 4 个名额里有 2 个被静默跳过 ⇒ 池子 14 队 ⇒ 最后一个 pot 只有 2 队
//    ⇒ panic。修法：finalize 之前先补槽（`maybe_playoffs` 内），并把
//    `maybe_fill_b_playoffs` 的入口改成 `sab_comps().or_else(sab_comps_all)`。
//
// ② **world 偏移会随版本挪**：旧版按 `world+0x17a40` 取「当前年份」再筛条目，
//    而抽签函数里这个读取点在新版变成了 `mov ecx,[rax+0x18010]` —— 读错位置
//    ⇒ 年份永远匹配不上 ⇒ 整段静默跳过，cap 归一生效不了，同样崩。
//    0.6.5 上更早就这样：旧 `find_world` 用 0x16938/0x17478/0x173e8 做形状校验，
//    版本一对不上就返回 None。修法：**年份改从条目内部取（+0x48，结构体自身
//    布局，不随 world 挪动）**，取全表最大值当当前赛季；`find_world` 换成一个
//    只在固定偏移上做的**结构校验**（`seed_table_ok`），不做宽范围扫描 ——
//    误判会往野内存写数据，那比不修更糟。
//
// ⚠️ 2026-10-25 二次核对（本机切到 0.6.5 后直接反汇编两个 exe）：
//    条目内部布局完全一致（0x58 / 年份 +0x48 / 类型 +0x50 单字节 / 槽位 0x18），
//    但**种子表在 world 里的基址是不同的**：
//      · beta build 26099334：ptr +0x169a8、len +0x169b0、年份字段 +0x18010
//      · public build 26098872 (0.6.5)：ptr +0x16800、len +0x16808、年份字段 +0x177a0
//    所以「单一固定偏移」这条在 0.6.5 上本来是失效的（cap 归一化不生效，
//    只剩 B 组补槽那一道保险）。现在改成 `SEED_OFFS` 候选列表，逐个用
//    `seed_table_ok` 结构校验 —— 结构不符的候选会被直接否掉，不会误写内存。
static WORLD_ADDR: AtomicUsize = AtomicUsize::new(0);

/// 定位尝试计数（找不到就退避，避免每个 tick 白扫 130 个候选）。
static SEED_TRIES: AtomicUsize = AtomicUsize::new(0);

/// 各版本上种子表 `Vec<InternationalSeedAllocation>` 的 ptr 偏移。
///
/// 2026-10-25 反汇编两个真实 exe 得到的实测值（条目内部布局完全相同，
/// 只有 world 里的基址不同）：
///   - beta build 26099334（0.7.0_beta2）：ptr `+0x169a8`、len `+0x169b0`、年份字段 `+0x18010`
///   - public build 26098872（**0.6.5**）：ptr `+0x16800`、len `+0x16808`、年份字段 `+0x177a0`
///
/// 全部靠 `seed_table_ok` 的结构校验确认（len 1..=64、每条类型 ≤3、
/// 三组槽位全可读、至少一条申请了队伍），所以列表里多列几个不会有副作用：
/// 命中不了的候选会被结构校验直接否掉，不会误写野内存。
const SEED_OFFS: &[usize] = &[0x169a8, 0x16800];
/// 一条 `InternationalSeedAllocation`：三个 `Vec<SeedSlotEntry>` + 年份 + 类型。
const SEED_ENTRY_SIZE: usize = 0x58;
/// 一条 `SeedSlotEntry`（`{league/region id, count, ..}`）。
const SEED_SLOT_SIZE: usize = 0x18;

/// 一组槽位（`Vec<SeedSlotEntry>`）里「申请了队伍」的赛区数；结构不合法返回 None。
///
/// 只看结构不看具体数字 —— 数字各版本/各年份都不同，但「联赛/赛区 id 很小、
/// 每个赛区申请的队数 ≤ 16」恒定成立。
fn seed_slots_live(ptr: u64, len: u64) -> Option<u32> {
    if len > 32 || (len > 0 && ptr < 0x10000) {
        return None;
    }
    let mut live = 0u32;
    for k in 0..len as usize {
        let a = ptr as usize + k * SEED_SLOT_SIZE;
        let (Some(r), Some(c)) = (seedscan::rdu64(a), seedscan::rdu64(a + 8)) else {
            return None;
        };
        // 第一个字段是联赛/赛区 id：league 0..=11、region 0..=5 都落在这里。
        if r > 15 || c > 16 {
            return None;
        }
        if c > 0 {
            live += 1;
        }
    }
    Some(live)
}

/// `w + off - 8` 处是不是一个 `Vec<InternationalSeedAllocation>`。
///
/// 返回其中「真的有队伍」的分配表条数；0 = 不像。
///
/// 因为只在这个**唯一偏移**上校验（不做宽扫），条件可以定得很严：长度合理、
/// 每条记录的赛事类型 ≤ 3、三组槽位全部可读且字段在范围内，并且整体至少有
/// 一条记录申请了队伍。随机内存几乎不可能同时满足。
fn seed_table_ok(w: usize, off: usize) -> Option<usize> {
    let (Some(cap), Some(ptr), Some(len)) = (
        seedscan::rdu64(w + off - 8),
        seedscan::rdu64(w + off),
        seedscan::rdu64(w + off + 8),
    ) else {
        return None;
    };
    if len == 0 || len > 64 || cap < len || ptr < 0x10000 {
        return None;
    }
    let mut live = 0usize;
    for e in 0..len as usize {
        let b = ptr as usize + e * SEED_ENTRY_SIZE;
        // +0x50 是赛事类型（单字节；引擎自己也是 `cmp byte ptr [..+0x50]`）。
        //
        // ⚠️ 只当「合理性上限」用，不假设枚举从 0 还是从 1 起：
        // 建表方在 0.6.5 上是 `lea rcx,[rdx-1]; cmp rcx,3` —— 即**入参** rdx 落
        // 1..=4，但落盘的是 rdx 还是 rdx-1 没能从二进制里确证。旧版写死 `> 3`
        // 就等于赌「从 0 起」：一旦引擎存的是 1..=4，第四类赛事（西区）会让整张
        // 表被判成无效 ⇒ 修正永久静默失效。放宽到 8 仍然远小于随机内存的命中率，
        // 而正确性本来就不依赖这个数字（归一化按年份 + 槽位判定，见
        // `maybe_fix_cup_allocation`）。
        let ty = seedscan::rdu8(b + 0x50)?;
        if ty > 8 {
            return None;
        }
        let mut slots_live = 0u32;
        for (po, lo) in [(0x08usize, 0x10usize), (0x20, 0x28), (0x38, 0x40)] {
            let (p, l) = (seedscan::rdu64(b + po)?, seedscan::rdu64(b + lo)?);
            slots_live += seed_slots_live(p, l)?;
        }
        if slots_live > 0 {
            live += 1;
        }
    }
    (live > 0).then_some(live)
}

/// 找种子分配表：返回 `(world, 表在 world 里的偏移)`。
///
/// **只在已知的几个偏移上做结构校验，不做宽范围扫描。** 已知偏移见
/// `SEED_OFFS`（0.7.0_beta2 = 0x169a8、0.6.5 = 0x16800，都是反汇编实测）。
/// 如果将来真的挪到别处，这里会返回 None（种子表修正失效），由
/// `maybe_playoffs` 里的 B 组季后赛兜底保证抽签池不缺队 —— 宁可不修，
/// 也不能往野内存写数据把游戏写崩。
fn locate_seed_table(s: usize) -> Option<(usize, usize)> {
    if s < 0x10000 {
        return None;
    }
    let cached_w = WORLD_ADDR.load(Ordering::Relaxed);
    if cached_w != 0 {
        for &off in SEED_OFFS {
            if seed_table_ok(cached_w, off).is_some() {
                return Some((cached_w, off));
            }
        }
    }
    // 找不到就退避，避免每个 tick 白扫 130 个候选。
    //
    // ⚠️ 旧版是「前 4 次照找，之后每 64 次才重试」。`SEED_TRIES` 只统计**失败**
    // 次数，而 tick 是按天推进的 —— 一旦前 4 次（开服读档时种子表往往还没建）
    // 就耗尽，接下来每 64 个 tick 才重试一次 = **64 天的盲区**。国际杯抽签在
    // 5/4 / 10/19，表要是此后才出现，整个 season 的 cap 归一化都不会执行
    // （而且 `on_server_start` 也不重置这个计数，同进程换存档继续带着旧值）。
    // 现在改成指数退避：1、2、4、8…直到封顶 32，命中后清零。最坏情况也只需要
    // 32 个 tick（一个月）就能恢复，而不是 64。
    let n = SEED_TRIES.fetch_add(1, Ordering::Relaxed);
    if n >= 4 {
        let cap = 32usize;
        let backoff = (1usize << (n - 4).min(5)).min(cap);
        if n % backoff != 0 {
            return None;
        }
    }
    let mut cands: Vec<usize> = vec![s];
    for off in (0..0x400).step_by(8) {
        if let Some(v) = seedscan::rdu64(s + off) {
            if v > 0x10000 && v % 8 == 0 && v as usize != s {
                cands.push(v as usize);
            }
        }
    }
    for &w in cands.iter().take(130) {
        for &off in SEED_OFFS {
            if seed_table_ok(w, off).is_some() {
                // 命中了就把失败计数清零：下次真失效能立刻重新退避。
                WORLD_ADDR.store(w, Ordering::Relaxed);
                SEED_TRIES.store(0, Ordering::Relaxed);
                return Some((w, off));
            }
        }
    }
    None
}

/// 读档 / 换存档时作废定位状态：`WORLD_ADDR` 属于上一份存档的堆，留着只会
/// 让新的这份先做一轮注定失败的校验；`SEED_TRIES` 不清零则会把上一份存档的
/// 退避进度带过来（旧版就是漏了这一步）。
fn seed_locate_reset() {
    WORLD_ADDR.store(0, Ordering::Relaxed);
    SEED_TRIES.store(0, Ordering::Relaxed);
}

/// 5/4「Challengers E」抽签池：`0x1416db2d2` 里用 `[tournament+0x68]` 选 vec，
/// Challengers E 的类型是 2 → 用种子表 **vec1**（+0x20/+0x28），不是 vec0。
/// 引擎分配的 vec1 = (region0,6)(region1,6)(region5,4)。region 5 = TACJ 被本 mod
/// 用成了 KPL B 组，B 组赛季末 finalized、playoffs 清空，1-6 名取队返回 None，
/// 这 4 个槽位凑不出队 → 池子只剩 12 队 → 4 组 × 4 队的分组赛在
/// tournament.rs:2326 越界（len 3, index 3）。
///
/// 每个条目取队名次都从 1 开始，所以同一赛区不能拆成两个条目（会取到重复队），
/// 只能把凑不出队的赛区并到同 vec 里「赛区列表里有、且队够」的赛区上：
///   - vec0（Masters，region 0..5）：只有 region 5 供不出队 → 并到 region 0；
///   - vec1（Challengers E，赛区 0/1/5）：region 5 供不出，且上一版误改成 region 2
///     的条目也要收回（region 2 不在这项的赛区列表里，会被整条跳过）→ 并到 0/1；
///   - vec2（Challengers W，region 2/3/4）：只处理 region 5（正常不会出现）。
/// 每个赛区最多取 10 名（comp 0/1/2/3/4 的 1..10 名都实测可取）。
fn maybe_fix_cup_allocation(ctx: &mut StableServerCtx<'_>) {
    // 诊断摘要（写进 mod 存档命名空间，反馈者把存档发来就能看到实际状态）。
    // 只在内容变化时才写，避免每 tick 把存档标脏。
    let mut diag = String::new();
    let (w, off) = match locate_seed_table(ctx.raw_state() as usize) {
        Some(v) => v,
        None => {
            diag.push_str("locate=none");
            report_seed_diag(ctx, &diag);
            return;
        }
    };
    let (Some(ptr), Some(len)) = (
        seedscan::rdu64(w + off),
        seedscan::rdu64(w + off + 8),
    ) else {
        diag.push_str(&format!("locate=0x{:x}+0x{:x} hdr=unreadable", w, off));
        report_seed_diag(ctx, &diag);
        return;
    };
    if len == 0 || len > 64 || ptr < 0x10000 {
        diag.push_str(&format!(
            "locate=0x{:x}+0x{:x} len={} ptr=0x{:x} bad",
            w, off, len, ptr
        ));
        report_seed_diag(ctx, &diag);
        return;
    }
    diag.push_str(&format!("off=0x{:x} len={}", off, len));
    // 年份：从**条目内部**取（+0x48，结构体自身布局，不随 world 挪动）。
    //
    // 旧版读的是 world 里的「当前年份」字段（world+0x17a40），那个字段在
    // 2026-10-21 的更新里挪到了 0x18010 —— 偏移一错，年份就永远匹配不上，
    // 整段静默失效，抽签池随之退化并崩溃。
    //
    // ⚠️ 但**不能只改「最新年份」那一条**：建表方是 append（0.6.5 上
    // `mov [rcx+rdx+0x50], r8; inc rsi; mov [r9+0x16808], rsi`），若引擎提前
    // 备好了下一赛季的条目，全表最大值就指向**明年的空表**，归一化会被写到
    // 错的那条上，今年这份反而一份不动。所以：只改「申请了队伍」的条目 ——
    // 空表本来就没什么可归一的，真正要修的那些一定有队伍。
    for e in 0..len as usize {
        let base = ptr as usize + e * SEED_ENTRY_SIZE;
        // +0x50 是赛事类型（单字节）。只做合理性上限，不赌枚举起点（见
        // `seed_table_ok` 里的说明）。
        let Some(ty) = seedscan::rdu8(base + 0x50) else {
            continue;
        };
        if ty > 8 {
            continue;
        }
        // 三条都空 = 还没排队的条目，跳过。
        let has_slots = [(0x08usize, 0x10usize), (0x20, 0x28), (0x38, 0x40)]
            .iter()
            .any(|&(po, lo)| {
                seedscan::rdu64(base + lo).unwrap_or(0) > 0
                    && seedscan::rdu64(base + po).unwrap_or(0) >= 0x10000
            });
        if !has_slots {
            continue;
        }
        diag.push_str(&format!(
            " e{}:ty={},y=0x{:x}",
            e,
            ty,
            seedscan::rdu64(base + 0x48).unwrap_or(0)
        ));
        for (vi, (poff, loff)) in [(0x08usize, 0x10usize), (0x20, 0x28), (0x38, 0x40)]
            .iter()
            .enumerate()
        {
            let (Some(vlen), Some(vptr)) = (
                seedscan::rdu64(base + loff),
                seedscan::rdu64(base + poff),
            ) else {
                continue;
            };
            if vlen == 0 || vlen > 32 || vptr < 0x10000 {
                continue;
            }
            // 引擎分组约束（0x1416dc3f7 起的重排循环）：抽签按种子表顺序每 4 队切
            // 一组，并记录「组内位置 → 联赛」出现次数，要求次数 < 阈值，否则重排
            // （最多 10000 次）后退化成不完整的小组，抽签函数随后 panic
            // （tournament.rs 的 len 2 index 2 就是这么来的）。
            // 阈值 [rbp+0x510]：Challengers=2、Masters/Champions=1。
            // 一轮抽签里每个联赛最多占满「阈值」个完整小组：
            //   vec0（Masters/Champions）：4 队/赛区
            //   vec1/vec2（Challengers）：8 队/赛区
            // 例：vec1 塞成 (0,10)(1,6) 时，前两组把联赛 0 占满 4 个位置各 2 次，
            // 第三组无论怎么排都会撞 2 >= 2 → 必然失败。
            let cap: u64 = if vi == 0 { 4 } else { 8 };
            // 引擎这项赛事认的赛区；不在列表里的赛区供不出队，必须把名额让出来。
            let good: &[u64] = match vi {
                1 => &[0, 1],
                2 => &[2, 3, 4],
                _ => &[0, 1, 2, 3, 4],
            };
            let mut total = 0u64;
            let mut kept = 0u64;
            for k in 0..vlen as usize {
                let ea = vptr as usize + k * SEED_SLOT_SIZE;
                let (Some(r), Some(c)) =
                    (seedscan::rdu64(ea), seedscan::rdu64(ea + 8))
                else {
                    continue;
                };
                total += c;
                let keep = if !good.contains(&r) {
                    0
                } else {
                    c.min(cap)
                };
                kept += keep;
                if keep != c {
                    unsafe { core::ptr::write_volatile((ea + 8) as *mut u64, keep) };
                }
            }
            // 去掉的队（超上限 / 赛区供不出）再按 cap 匀给同 vec 里还有空位的赛区。
            let mut left = total.saturating_sub(kept);
            for &gr in good {
                if left == 0 {
                    break;
                }
                let Some(tk) = (0..vlen as usize).find(|&k| {
                    seedscan::rdu64(vptr as usize + k * SEED_SLOT_SIZE) == Some(gr)
                }) else {
                    continue;
                };
                let ta = vptr as usize + tk * SEED_SLOT_SIZE;
                let tc = seedscan::rdu64(ta + 8).unwrap_or(0);
                let room = cap.saturating_sub(tc);
                let add = room.min(left);
                if add == 0 {
                    continue;
                }
                unsafe { core::ptr::write_volatile((ta + 8) as *mut u64, tc + add) };
                left -= add;
            }
            diag.push_str(&format!(" v{}={}/{}", vi, total, kept));
        }
    }
    report_seed_diag(ctx, &diag);
}

/// 把种子表诊断写进 mod 存档命名空间（`kpl_diag_seed`）。
///
/// 只在内容变化时写 —— 这段每 tick 都会跑，无条件写会把存档一直标脏。
/// 反馈者把 `.data` 存档发来时，解压后能直接 grep 到这个键，看到：
/// 定位到哪个偏移、表里有几条、每条的类型/年份、以及每个 vec 归一前的
/// 原始总名额和归一后保留的名额。这样「修法到底有没有生效」就不用猜了。
fn report_seed_diag(ctx: &mut StableServerCtx<'_>, diag: &str) {
    if diag.is_empty() {
        return;
    }
    // 存档值是短字符串，别撑爆。`truncate` 落在 UTF-8 字符中间会 panic，
    // 这里按字符边界砍（内容本来就是 ASCII，但别留隐患）。
    let s: String = diag.chars().take(400).collect();
    if ctx.save_get_string("kpl_diag_seed").as_deref() == Some(s.as_str()) {
        return;
    }
    ctx.save_set_string("kpl_diag_seed", &s);
}

// ======================== 杯赛席位替换（挂名队 / 重复队 -> 真队） ========================
//
// 背景：国际杯参赛队按「联赛最终名次」取——Masters 取各赛区 1-4，Challengers
// 东/西区取 5-10。CN 赛区第 7-10 名是 0-0 的挂名队（TCG/ZQ/DSM…），于是它们
// 会被抽进东区；另外名次编码之前 RW 在 S/A 两张表里都有名次，会同时出现在
// Masters 和东区。
//
// 改名额分配（少发 CN 席位）实测走不通：东区是 12 队 4 组 × 3，少 2 队就变成
// 4 组 × 2，抽签兜底分配越界崩溃（tournament.rs len 2 index 2）。
// 所以保留席位，**抽签之后**只改杯赛记录里的队伍：
//   - 挂名队 / 已经出现在前面杯赛里的真队 -> 没进任何杯赛的真 KPL 队
//     （候选顺序 = 官方最终名次，其次 team id）
//   - 只动 TournamentCompetition 的 team_seeds/groups/statistics 和组内比赛的
//     team1/team2；不碰积分表、名次、升降级。
//   - 幂等；任何一场小组/淘汰赛已 End（或杯赛已 finalize）就整届跳过。
const SWAP_CUP_FILLERS: bool = true;

/// 官方最终 1-10 名（统一季后赛 5 场排位赛的结果，和「KPL 最终名次」新闻同源）。
/// 季后赛没打完/存档里没有槽位 id 时返回空。
fn final_rank_teams(ctx: &StableServerCtx<'_>) -> Vec<usize> {
    let Some(c) = sab_comps(ctx).or_else(|| sab_comps_all(ctx)) else {
        return Vec::new();
    };
    let Some(s_mids) = comp_mids(ctx, c.s) else {
        return Vec::new();
    };
    if s_mids.len() < 45 {
        return Vec::new();
    }
    let tag = s_mids[0];
    let (Some(s_po), Some(a_po)) = (
        save_id_list(ctx, &format!("po_sids_{}", tag)),
        save_id_list(ctx, &format!("po_aids_{}", tag)),
    ) else {
        return Vec::new();
    };
    if s_po.len() < 8 || a_po.len() < 8 {
        return Vec::new();
    }
    let mut po_mids: Vec<usize> = Vec::with_capacity(16);
    for k in 0..8 {
        po_mids.push(s_po[k]);
        po_mids.push(a_po[k]);
    }
    let mut out = Vec::with_capacity(10);
    for mid in [po_mids[14], po_mids[15], po_mids[13], po_mids[11], po_mids[7]] {
        let (Some((w, _, _)), Some(l)) = (match_result(ctx, mid), po_loser_of(ctx, mid)) else {
            return Vec::new();
        };
        out.push(w);
        out.push(l);
    }
    out
}

/// 只取 `"<num>":` 形式的对象键（team_seeds 的 key 就是 team id；value 是种子号）。
fn json_num_keys(json: &str) -> Vec<usize> {
    let b = json.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < b.len() {
        if b[i] == b'"' {
            let mut j = i + 1;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            if j > i + 1 && j + 1 < b.len() && b[j] == b'"' && b[j + 1] == b':' {
                if let Ok(v) = json[i + 1..j].parse::<usize>() {
                    out.push(v);
                }
            }
        }
        i += 1;
    }
    out
}

/// 挂名队不许买人：把它们的转会预算和工资预算清零。
///
/// 挂名队（TCG / ZQ / DSM 这类）只是凑数的空壳，队伍数据里有 `transfer_budget`
/// 和 `salary_budget` 两个字段。引擎的 AI 会在转会期拿着预算去抢真 KPL 队的
/// 选手，导致玩家开档后看到「自己的首发被挂名队买走了」。清零后它们出不起价，
/// 转会窗口里就不会再出现在候选人的报价列表里。
///
/// 每个 management tick 都查一遍：赛季滚动 / 赞助结算后引擎可能把预算写回来。
fn block_filler_transfers(ctx: &mut StableServerCtx<'_>) {
    // 只清 CN 赛区联赛里的队，别把全部 Team 都扫一遍（`is_cn_filler` 本身
    // 要先读队名，全扫等于每 tick 几十次 FFI）。
    let teams: Vec<usize> = ctx
        .record_ids(RecordKindV1::Team)
        .into_iter()
        .filter(|&t| is_filler_team(&team_name(ctx, t)))
        .collect();
    for t in teams {
        if !is_cn_filler(ctx, t) {
            continue;
        }
        // 0 = 出不起任何报价。负数不写，避免引擎把它当成「欠债」触发别的逻辑。
        // 先读再写：预算已经是 0 就不要写 —— 写会把记录标脏，引擎每 tick 都要
        // 重新持久化，这是「推挡慢」的一个来源。
        for field in ["transfer_budget", "salary_budget"] {
            let cur = ctx.team_get_i64(t, field);
            if cur != Some(0) {
                rec_team_set_i64(ctx, t, field, 0);
            }
        }
    }
}

/// CN 赛区的挂名队。
///
/// ⚠️ 判定必须是**白名单**（队名在 12 个挂名名单里），不能是「非真队即挂名」的
/// 黑名单。0.7.0 起开档多了 `Expansion`（在二级联赛新建一支空阵容队），玩家
/// 自己的新队既不在 18 真队里也不在 12 挂名里 —— 用黑名单会把它当成挂名队，害
/// 它买不了人、还会被下面的 K甲 归位逻辑一脚踢下二级联赛。
///
/// 联赛 id 也不再硬编码：用名字查（`TACC/TACC2/TACJ` = S/A/B，`TACJ2` = K甲），
/// 免得游戏内部记录顺序变化后整条判定失效。
fn is_cn_filler(ctx: &StableServerCtx<'_>, t: usize) -> bool {
    if !is_filler_team(&team_name(ctx, t)) {
        return false;
    }
    matches!(
        comp_league_name_of_team(ctx, t).as_deref(),
        Some("TACC") | Some("TACC2") | Some("TACJ") | Some("TACJ2")
    )
}

/// 队伍所属联赛的**名字**（TACC / TACC2 / TACJ / TACJ2 / TACK …）。
fn comp_league_name_of_team(ctx: &StableServerCtx<'_>, t: usize) -> Option<String> {
    let lid = team_league(ctx, t)?;
    ctx.record_get_string(RecordKindV1::League, lid, "name")
}

/// 一次性替换 JSON 对象里 `"<old>":` 的键（不会链式替换）。只替换深度 >= min_depth
/// 的键——groups 里第 1 层是小组下标（"0".."3"），第 2 层才是 team id。
fn json_swap_keys(json: &str, map: &[(usize, usize)], min_depth: usize) -> String {
    let mut out = String::with_capacity(json.len());
    let mut depth = 0usize;
    let mut i = 0usize;
    while i < json.len() {
        let b = json.as_bytes()[i];
        if b == b'{' {
            depth += 1;
            out.push('{');
            i += 1;
            continue;
        }
        if b == b'}' {
            depth = depth.saturating_sub(1);
            out.push('}');
            i += 1;
            continue;
        }
        if b == b'"' {
            // 先尝试数字键
            let mut j = i + 1;
            while j < json.len() && json.as_bytes()[j].is_ascii_digit() {
                j += 1;
            }
            if j > i + 1
                && j + 1 < json.len()
                && json.as_bytes()[j] == b'"'
                && json.as_bytes()[j + 1] == b':'
            {
                let old = json[i + 1..j].parse::<usize>().ok();
                if depth >= min_depth {
                    if let Some(old) = old {
                        if let Some((_, new)) = map.iter().find(|(o, _)| *o == old) {
                            out.push('"');
                            out.push_str(&new.to_string());
                            out.push('"');
                            i = j + 1; // 冒号留给下一轮原样拷贝
                            continue;
                        }
                    }
                }
                out.push_str(&json[i..j + 2]); // 含收尾引号和冒号
                i = j + 2;
                continue;
            }
            // 普通字符串（含中文值）：整段拷贝
            let mut j = i + 1;
            while j < json.len() && json.as_bytes()[j] != b'"' {
                j += 1;
            }
            if j < json.len() {
                out.push_str(&json[i..=j]);
                i = j + 1;
            } else {
                out.push_str(&json[i..]);
                i = json.len();
            }
            continue;
        }
        let ch_len = json[i..].chars().next().map_or(1, |c| c.len_utf8());
        out.push_str(&json[i..i + ch_len]);
        i += ch_len;
    }
    out
}

/// 一次性替换 `"Normal":<old>` 里的队 id（team1/team2）。
fn json_swap_teams(json: &str, map: &[(usize, usize)]) -> String {
    const NEEDLE: &str = "\"Normal\":";
    let mut out = String::with_capacity(json.len());
    let mut i = 0usize;
    while i < json.len() {
        if json[i..].starts_with(NEEDLE) {
            let start = i + NEEDLE.len();
            let mut j = start;
            while j < json.len() && json.as_bytes()[j].is_ascii_digit() {
                j += 1;
            }
            if j > start {
                if let Ok(old) = json[start..j].parse::<usize>() {
                    out.push_str(NEEDLE);
                    match map.iter().find(|(o, _)| *o == old) {
                        Some((_, new)) => out.push_str(&new.to_string()),
                        None => out.push_str(&json[start..j]),
                    }
                    i = j;
                    continue;
                }
            }
        }
        let ch_len = json[i..].chars().next().map_or(1, |c| c.len_utf8());
        out.push_str(&json[i..i + ch_len]);
        i += ch_len;
    }
    out
}

fn maybe_swap_cup_fillers(ctx: &mut StableServerCtx<'_>) {
    if !SWAP_CUP_FILLERS {
        return;
    }
    let rank = final_rank_teams(ctx);
    if rank.len() != 10 {
        return;
    }
    let mut tids = ctx.record_ids(RecordKindV1::TournamentCompetition);
    tids.sort_unstable();
    if tids.is_empty() {
        return;
    }

    struct Seat {
        tid: usize,
        teams: Vec<usize>,
        gms: Vec<usize>,
        editable: bool,
    }
    let mut seats: Vec<Seat> = Vec::new();
    let mut placed: Vec<usize> = Vec::new();
    for &tid in &tids {
        let Some(seeds_json) =
            ctx.record_get_json(RecordKindV1::TournamentCompetition, tid, "team_seeds")
        else {
            continue;
        };
        let teams = json_num_keys(&seeds_json);
        if teams.is_empty() {
            continue;
        }
        let gms = ctx
            .record_get_json(RecordKindV1::TournamentCompetition, tid, "group_matches")
            .map(|j| parse_ids(&j))
            .unwrap_or_default();
        let tms = ctx
            .record_get_json(
                RecordKindV1::TournamentCompetition,
                tid,
                "tournament_matches",
            )
            .map(|j| parse_ids(&j))
            .unwrap_or_default();
        let fin = ctx
            .record_get_json(RecordKindV1::TournamentCompetition, tid, "finalized")
            .as_deref()
            == Some("true");
        let started = fin || gms.iter().chain(tms.iter()).any(|&m| is_played(ctx, m));
        placed.extend(teams.iter().copied());
        seats.push(Seat {
            tid,
            teams,
            gms,
            editable: !started,
        });
    }
    if seats.is_empty() {
        return;
    }
    placed.sort_unstable();
    placed.dedup();

    // 候选：没进任何杯赛的真 KPL 队；先按官方最终名次，再按 team id。
    let mut order: Vec<usize> = rank.clone();
    order.extend(all_real_kpl_team_ids(ctx));
    let mut used = placed.clone();
    let mut cands: Vec<usize> = Vec::new();
    for t in order {
        if used.contains(&t) || cands.contains(&t) {
            continue;
        }
        cands.push(t);
        used.push(t);
    }

    let mut ci = 0usize;
    let mut assigned: Vec<usize> = Vec::new();
    for s in &seats {
        if !s.editable {
            assigned.extend(s.teams.iter().copied());
            continue;
        }
        // 要换掉的席位：CN 挂名队，或已经出现在前面（更高优先级）杯赛里的真队。
        let mut map: Vec<(usize, usize)> = Vec::new();
        for &t in &s.teams {
            let dup = is_real_kpl(&team_name(ctx, t)) && assigned.contains(&t);
            if !(is_cn_filler(ctx, t) || dup) {
                continue;
            }
            let Some(&new) = cands.get(ci) else {
                break;
            };
            ci += 1;
            map.push((t, new));
        }
        if map.is_empty() {
            assigned.extend(s.teams.iter().copied());
            continue;
        }

        // groups 是数组：[{team_id:{stat}}, ...]，队 id 键在第 1 层（没有小组下标键）。
        for (field, min_depth) in [
            ("team_seeds", 1usize),
            ("groups", 1usize),
            ("statistics", 1usize),
        ] {
            let Some(cur) =
                ctx.record_get_json(RecordKindV1::TournamentCompetition, s.tid, field)
            else {
                continue;
            };
            let want = json_swap_keys(&cur, &map, min_depth);
            if want != cur {
                rec_set_json(ctx, RecordKindV1::TournamentCompetition, s.tid, field, &want);
            }
        }
        for &m in &s.gms {
            for field in ["team1", "team2"] {
                let Some(cur) = ctx.record_get_json(RecordKindV1::Match, m, field) else {
                    continue;
                };
                let want = json_swap_teams(&cur, &map);
                if want != cur {
                    rec_set_json(ctx, RecordKindV1::Match, m, field, &want);
                }
            }
        }

        let mut now = s.teams.clone();
        for x in now.iter_mut() {
            if let Some((_, n)) = map.iter().find(|(o, _)| *o == *x) {
                *x = *n;
            }
        }
        assigned.extend(now);
    }
}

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
const UNIFIED_PLAYOFFS: bool = true;
/// 统一季后赛 16 场全部打完后，把 S 容器(comp 1)的 `playoffs` 数组重排成
/// 引擎 6 队双败模板能正确读出 1-6 名的顺序（只改数组顺序，不改任何比分）。
/// 目标槽序：[任意, 任意, #189(负者狼队), #188(负者EDG.M), 任意,
///            #193(负者JDG), #194(负者TTG), #195(RW胜/AG负)]
/// 引擎按 1=slot7胜者、2=slot7负者、3=slot6负者、4=slot5负者、
/// 5/6=slot2/slot3负者(按积分排序) 计算，因此 5/6 会变成狼队/EDG.M。
const ENCODE_S_RANKING: bool = true;
/// A组(TACC2, league 7) 和 B组(TACJ, league 5) 不再单独发奖。
/// 统一名次只在 S组(league 1) 的 prize_money 发一次，避免同一支队
/// 在两张表里各拿一份（实测 TTG 3+5、JDG 1.5+2.5、RW 10+0.8）。
/// B组 playoffs 被清空、1-6 名取不到，本来也发不出。
const ZERO_AB_PRIZES: bool = true;
/// 季后赛 16 场全部打完后，按真实比赛结果（含 7-8、9-10 名排位赛）推一条
/// 「KPL 最终名次」新闻。引擎自带的冠军新闻 7-10 名读的是积分榜，会列出
/// 挂名队；这条新闻给出权威的完整 1-10 名（1-6 双败、7-10 排位赛）。
const PUSH_RANK_NEWS: bool = true;

/// 奖金由 mod 自己发（`Team.total_balance`），不再依赖引擎的 `League.prize_money`。
///
/// 原因（2026-11-22 实测）：引擎的 `prize_money` 是**定长 5 档**，只认 1–5 名；
/// 我们的统一季后赛是 1–10 名（1–6 双败 + 7–10 排位赛），6 名以后结构上发不出钱。
/// 而 A/B 两张表又被 `ZERO_AB_PRIZES` 清零，实测存档里 TACJ 和 TACC2 都是
/// `[0,0,0,0,0]` —— 除 S 组前 5 名外全联盟一分钱没有。
///
/// 数额口径（用户 2026-11-22 定）：按游戏 S 组的 5 档数值
/// `10 / 5 / 3 / 1.5 / 0.8`（单位：亿），摊到 10 个名次上：
///   第 1 名 → 10；第 2 名 → 5；第 3/4/5 名 → 3；第 6/7/8 名 → 1.5；第 9/10 名 → 0.8。
/// 11/12 名（A5/A6，第二轮后淘汰、不进季后赛）不发。幂等键 `prize_paid_{tag}`。
const PAY_PRIZES: bool = true;
/// 每个名次对应的奖金（亿），索引 = 名次 - 1；第 11/12 名不在表里 = 0。
const PRIZE_BY_RANK: [f64; 10] = [10.0, 5.0, 3.0, 3.0, 3.0, 1.5, 1.5, 1.5, 0.8, 0.8];
/// 发奖失败最多重试几次（每个管理 tick 一次）。全部到账或放弃后才推新闻。
const PRIZE_MAX_TRIES: usize = 8;

#[derive(Clone, Copy)]
enum PoSrc {
    Team(usize),
    Win(usize),
    Lose(usize),
}

/// 16 场季后赛蓝图（索引 = 槽位顺序：S0,A0,S1,A1,...），Win/Lose 指向蓝图索引。
fn po_plan(s: &[usize], a: &[usize]) -> Option<Vec<(PoSrc, PoSrc, &'static str)>> {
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

fn comp_playoff_ids(ctx: &StableServerCtx<'_>, cid: usize) -> Option<Vec<usize>> {
    ctx.record_get_json(RecordKindV1::LeagueCompetition, cid, "playoffs")
        .map(|j| parse_ids(&j))
}

/// 按 16 场季后赛的真实结果算出 1-10 名（A5/A6 不在表里 = 淘汰、无排名）。
///
/// 引用顺序见 `po_plan`：`po_mids[14]` 总决赛、`[15]` 3-4 名、`[13]` 5-6 名、
/// `[11]` 7-8 名、`[7]` 9-10 名。每一场：胜者拿奇数名次、负者拿下一个。
/// 任何一场没打完就返回 None（名次还没定，不能发奖）。
fn final_ranking(ctx: &StableServerCtx<'_>, po_mids: &[usize]) -> Option<Vec<usize>> {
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
    let mut seen = HashSet::new();
    if !out.iter().all(|t| *t > 0 && seen.insert(*t)) {
        return None;
    }
    Some(out)
}

/// 按名次发奖：改 `Team.total_balance`（单位与 games 内一致），并推一条明细新闻。
/// 幂等：赛季标记 `prize_paid_{tag}` 写过就跳过。
///
/// 读数用 `team_get_json("total_balance")` 再按数字原样加（不假设是整数还是浮点，
/// 也不假设单位 —— 只做「当前值 + 奖金」）。
fn pay_prizes(ctx: &mut StableServerCtx<'_>, po_mids: &[usize], tag: usize) {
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
            lines.push_str(&format!("{}. {}：+{} 亿\n", i + 1, team_name(ctx, t), amount));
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
            let now = ctx
                .team_get_json(t, "total_balance")
                .unwrap_or_else(|| "?".into());
            lines.push_str(&format!(
                "{}. {}：+{} 亿（余额 {}）\n",
                i + 1,
                team_name(ctx, t),
                amount,
                now.trim()
            ));
        } else {
            failed += 1;
            let raw = before.map(|b| b.trim().to_string()).unwrap_or_else(|| "读取失败".into());
            lines.push_str(&format!(
                "{}. {}：应发 {} 亿，未到账（资金字段原值={}）\n",
                i + 1,
                team_name(ctx, t),
                amount,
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
             数额口径：1 名 {} 亿、2 名 {} 亿、3-5 名 {} 亿、6-8 名 {} 亿、9-10 名 {} 亿；\
             11-12 名（A5/A6）第二轮后淘汰，不发奖金。",
            lines,
            PRIZE_BY_RANK[0],
            PRIZE_BY_RANK[1],
            PRIZE_BY_RANK[2],
            PRIZE_BY_RANK[5],
            PRIZE_BY_RANK[8]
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
///
/// ⚠️ 单位换算：奖金表按游戏 UI 的「亿」（1 亿 = 1e8 韩元）计。`data_setting` 里
/// 球队 `money` 也是这个量纲（北京JDG money=116 = 116 亿），而 `prize_money`
/// 就是 `[10,5,3,1.5,0.8]` 亿。但 `total_balance` 的存储量纲**没实测过** —— 可能是
/// 亿，也可能是原始韩元。所以按数值大小判：>= 1e6 视为原始单位（×1e8），
/// 否则视为亿（×1）。判错的最坏后果只是奖金多/少 1e8 倍，而回读校验会把它
/// 当成没到账 → 不写 paid 键 → 也绝不重复发。
fn add_amount(cur: &str, amount: f64) -> Option<String> {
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

/// 改写某个 competition 的 playoffs 数组（只在内容不同时写）。
fn set_comp_playoffs(ctx: &mut StableServerCtx<'_>, cid: usize, ids: &[usize]) -> bool {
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

fn po_loser_of(ctx: &StableServerCtx<'_>, mid: usize) -> Option<usize> {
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

fn po_ref_json(ctx: &StableServerCtx<'_>, src: PoSrc, mids: &[usize]) -> String {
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

fn save_id_list(ctx: &StableServerCtx<'_>, key: &str) -> Option<Vec<usize>> {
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
/// K甲(TACJ2) 保持 div1，B组(TACJ) 保持 div0，B↔K甲 的真升降级保留。
/// 幂等：只在不一致时写。旧存档读进来也会在第一个 tick 被纠正。
const SAME_TIER_SAB: bool = true;

/// S/A/B 同级：把各组联赛的 `division` 维持在期望值（A 组=0）。
fn enforce_same_tier(ctx: &mut StableServerCtx<'_>) {
    if !SAME_TIER_SAB {
        return;
    }
    for name in ["TACC", "TACC2", "TACJ"] {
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

/// 清掉还没开打的 `promotion_series`（只清 S / A 两个容器）。
/// B 组(TACJ, div0) 和 K甲(TACJ2, div1) 是真正的 B↔K甲 升降级，必须保留。
/// 幂等：空数组就跳过；已开打的也跳过（不能抹掉战绩）。
/// 清空的同时把两场附加赛的日期推到 2099 并标 `promotion_series_finalized`：
/// 数组空了以后引擎不该再去索引它，日期推走则避免它们被当成欠赛补打。
fn cancel_stale_promotion(ctx: &mut StableServerCtx<'_>) {
    let Some(c) = sab_comps(ctx).or_else(|| sab_comps_all(ctx)) else {
        return;
    };
    for cid in [c.s, c.a] {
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
                rec_set_string(ctx,
                    RecordKindV1::Match,
                    mid,
                    "date",
                    "2099-12-31T00:00:00",
                );
            }
        }
    }
}

/// 把 CN 三个联赛(1=S / 5=B / 7=A)的引擎奖金表清零 —— 奖金改由 `pay_prizes`
/// 直接发到球队资金，按官方 1-10 名（引擎只有 5 档，且 A/B 会被并进同一张名次表）。
/// 不清零就会重复发：引擎按它自己的名次发一次，mod 再按官方名次发一次。
/// 幂等：已经是 0 就不重复写。
fn zero_ab_prizes(ctx: &mut StableServerCtx<'_>) {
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
        let t = cur.trim();
        if t == "[0.0,0.0,0.0,0.0,0.0]" || t == "[0,0,0,0,0]" || t == "[]" {
            continue;
        }
        rec_set_json(ctx,
            RecordKindV1::League,
            lid,
            "prize_money",
            "[0.0,0.0,0.0,0.0,0.0]",
        );
    }
}

/// 完整 16 场季后赛赛程的落盘键（mod 存档命名空间，客户端面板读它）。
/// 每行一场，'\t' 分隔：`日期 \t 轮次名 \t team1 \t 比分1 \t 比分2 \t team2`。
/// 顺序 = 8 个季后赛日 × 2 场（S 容器槽 k + A 容器槽 k），和比赛日期一一对应。
/// 未确定的一方写 0，未打完的比分写 -1（都是客户端能识别的哨兵）。
const PO_BOARD_KEY: &str = "kpl_po_board";

/// 16 个槽位在面板/新闻里显示的轮次名（和 po_plan 的槽序一一对应）。
const PO_ROUND_CN: [&str; 16] = [
    "胜者组 R1", "败者组 R1", "胜者组 R1", "败者组 R1",
    "败者组 R2", "败者组 R2", "胜者组 R2", "9-10 名",
    "败者组 R3", "败者组 R3", "败者组 R4", "7-8 名",
    "败者组决赛", "5-6 名", "总决赛", "3-4 名",
];

fn po_day(ctx: &StableServerCtx<'_>, mid: usize) -> String {
    match_date(ctx, mid)
}

/// Match.date（per-tick 缓存）：季后赛面板 16 个槽位、新闻每一行都要读。
fn match_date(ctx: &StableServerCtx<'_>, mid: usize) -> String {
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
fn po_md(d: &str) -> String {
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
fn po_team(ctx: &StableServerCtx<'_>, mid: usize, field: &str) -> Option<usize> {
    let j = match_side(ctx, mid, field)?;
    let p = j.find("\"Normal\"")?;
    parse_ids(&j[p..]).first().copied()
}

/// 生成「日期 + 轮次 + 双方 + 比分」的一行。未定 = 待定，未打 = 不写比分。
fn po_line(ctx: &StableServerCtx<'_>, mid: usize, label: &str, with_score: bool) -> String {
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
fn clear_po_board(ctx: &mut StableServerCtx<'_>) {
    if ctx.save_contains_key(PO_BOARD_KEY) {
        ctx.save_remove_key(PO_BOARD_KEY);
    }
}

/// 把完整 16 场赛程写进存档（客户端面板的数据源）。幂等：内容没变就不写。
fn publish_po_board(
    ctx: &mut StableServerCtx<'_>,
    po_mids: &[usize],
    plan: &[(PoSrc, PoSrc, &'static str)],
) {
    let mut out = String::from("v1\n");
    for slot in 0..16 {
        let mid = po_mids[slot];
        // 顺序：日期 \t 轮次 \t team1 \t team2 \t 比分1 \t 比分2
        let t = |f: &str| {
            po_team(ctx, mid, f)
                .map(|id| id.to_string())
                .unwrap_or_else(|| "0".to_string())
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
fn push_po_day_news(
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

fn maybe_playoffs(ctx: &mut StableServerCtx<'_>) {
    if !UNIFIED_PLAYOFFS {
        return;
    }
    // 赛季末 A/B 容器会被本函数强制 finalize，之后 sab_comps（只看未 finalize
    // 的容器）会返回 None——不能因此就整段跳过，否则名次编码和最终名次新闻
    // 永远推不出去。
    let Some(c) = sab_comps(ctx).or_else(|| sab_comps_all(ctx)) else {
        return;
    };
    let (Some(s_mids), Some(a_mids)) = (comp_mids(ctx, c.s), comp_mids(ctx, c.a)) else {
        return;
    };
    if s_mids.len() < 45 || a_mids.len() < 45 {
        return;
    }
    if !s_mids[..45].iter().all(|m| is_played(ctx, *m))
        || !a_mids[..45].iter().all(|m| is_played(ctx, *m))
    {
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
            (s, a)
        }
    };
    let sk = format!("po_s_{}", tag);
    let ak = format!("po_a_{}", tag);
    // ⚠️ 快照读出来必须校验：旧版本按「只看胜场」排过名次，已把 0-0 挂名队
    // 排进前 6（实测 S 组 #6-#9 全是挂名队）并把这份脏名次写进了存档。
    // 如果照旧复用，新的排序修法永远不会生效 —— 又是一次「修法自失效」。
    // 所以：快照里前 6 含挂名队就判定为脏，作废重建。
    let snapshot_ok = |ids: &[usize]| {
        ids.len() >= 6 && !ids[..6].iter().any(|t| is_filler_team(&team_name(ctx, *t)))
    };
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
    let Some(plan) = po_plan(&s_rank, &a_rank) else {
        return;
    };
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
                rec_set_json(ctx, RecordKindV1::Match, mid, field, want);
            }
        }
    }
    // 完整 16 场赛程落盘（客户端「季后赛」面板的数据源）+ 每日战报新闻。
    // 放在对阵改写之后：上一轮刚打完时，下一轮的 WinnerOf/LoserOf 已经解析成真队。
    publish_po_board(ctx, &po_mids, &plan);
    push_po_day_news(ctx, tag, &po_mids, &plan);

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
}

// ============================ SAB 实验：6 真队三轮 ============================
// 结构：9 轮 × 5 槽 = 45 场 = 6 队的 3 个完整单循环（每循环 15 场）。
// YearSchedule 是全局一份、每轮固定 5 个 LeagueMatch 槽，Spring 裁到 9 轮后正好 45 个
// 槽位 —— 和「3 个单循环」严丝合缝。所以日历一格都不用动：把 45 个槽位全部改写成
// 6 真队之间的配对，4 个挂名队就一场不打（0-0），「借挂名比赛」这一招不再需要。
//
// 本版是**实验版**，要验证三件事：
//   ① 同 competition 内改写 team1/team2 会不会卡死（坑#7 是否只发生在跨 competition）；
//   ② 一个队在某轮打 2 场（6 队填 5 槽必然发生）引擎认不认；
//   ③ 0-0 挂名队赛季末会不会被 promotion_series 拉进去。
// 结果：kpl_sab_r6_log.txt（改写结果）、kpl_sab_r6.txt（改写后赛程 + 场次统计）、
//       kpl_sab_groups.txt（积分，含胜负）。
const R6_EXPERIMENT: bool = true;

/// 真 KPL 队名白名单 = roster_for 里有名单的 18 队。
fn is_real_kpl(name: &str) -> bool {
    roster_for(name).is_some()
}

/// 6 队圆桌法单循环：5 轮 × 3 场 = 15 组配对（"list[0] 固定、其余右旋"）。
fn rr_rounds6(teams: &[usize]) -> Vec<Vec<(usize, usize)>> {
    let n = teams.len();
    let mut list = teams.to_vec();
    let mut rounds = Vec::with_capacity(n - 1);
    for _ in 0..n - 1 {
        let mut pairs = Vec::with_capacity(n / 2);
        for i in 0..n / 2 {
            pairs.push((list[i], list[n - 1 - i]));
        }
        rounds.push(pairs);
        let last = list.pop().unwrap();
        list.insert(1, last);
    }
    rounds
}

/// 3 个单循环拍平成 45 组配对。圆桌法里 list[0] 每轮都排在第 1 对，所以拍平后它落在
/// index 0,3,6,...，每 5 槽最多出现 2 次 —— 不会出现一个队一轮打 3 场。
fn three_rr_pairs(teams: &[usize]) -> Vec<(usize, usize)> {
    let rounds = rr_rounds6(teams);
    let mut flat = Vec::new();
    for _ in 0..3 {
        for r in &rounds {
            for &p in r {
                flat.push(p);
            }
        }
    }
    flat
}

/// 联赛里有名单的真 KPL 队（从 standings 的队 id 里按队名白名单挑）。
fn real_teams_in(ctx: &StableServerCtx<'_>, cid: usize) -> Vec<usize> {
    let mut out = Vec::new();
    if let Some(j) = ctx.record_get_json(RecordKindV1::LeagueCompetition, cid, "standings") {
        for r in parse_standings(&j) {
            if is_real_kpl(&team_name(ctx, r.team)) {
                out.push(r.team);
            }
        }
    }
    out.sort_unstable();
    out
}

/// Match.team1 / team2 的原始 JSON（per-tick 缓存）。
fn match_side(ctx: &StableServerCtx<'_>, mid: usize, field: &str) -> Option<String> {
    let second = field == "team2";
    if let Some(v) = lock_tick().match_side.get(&(mid, second)).cloned() {
        return v;
    }
    let v = ctx.record_get_json(RecordKindV1::Match, mid, field);
    lock_tick().match_side.insert((mid, second), v.clone());
    v
}

fn match_team(ctx: &StableServerCtx<'_>, mid: usize, field: &str) -> Option<usize> {
    match_side(ctx, mid, field).and_then(|j| parse_ids(&j).first().copied())
}

fn set_match_teams(ctx: &mut StableServerCtx<'_>, mid: usize, a: usize, b: usize) -> bool {
    let ok1 = rec_set_json(ctx, RecordKindV1::Match, mid, "team1", &format!("{{\"Normal\":{}}}", a));
    let ok2 = rec_set_json(ctx, RecordKindV1::Match, mid, "team2", &format!("{{\"Normal\":{}}}", b));
    ok1 && ok2
}

/// 把 CN S/A/B 三个联赛的 45 场全部改写成「6 真队 × 3 个单循环」。幂等：配对由
/// standings 里的 6 真队决定，重复调用结果相同；前 45 场里已有打完的（旧档）就整联赛跳过。
fn make_sab_r6(ctx: &mut StableServerCtx<'_>) {
    if !R6_EXPERIMENT {
        return;
    }
    // ⚠️ 必须走 `sab_comps`（含赛季兜底），不能再用 `cn_d1_competitions`：
    // 那条链靠 `League.competitions` 反查，实测在夏季会指到上一届，
    // 结果是夏季 45 场维持引擎原样（10 队单循环），真队从没被重排成 3 个单循环。
    let Some(c) = sab_comps(ctx) else { return };
    for cid in [c.s, c.a, c.b] {
        let Some(mj) = ctx.record_get_json(RecordKindV1::LeagueCompetition, cid, "matches") else {
            continue;
        };
        let mids = parse_ids(&mj);
        let real = real_teams_in(ctx, cid);
        if mids.len() < 45 || real.len() != 6 {
            continue;
        }
        if mids[..45].iter().any(|m| is_played(ctx, *m)) {
            continue;
        }
        for (i, &(a, b)) in three_rr_pairs(&real).iter().enumerate() {
            set_match_teams(ctx, mids[i], a, b);
        }
    }
}

// ============================ 每轮积分清零（轮次边界） ============================
// KPL SAB 的语义是「每轮战绩重算」：一轮打完，名次被记录，然后所有队回到 0-0
// 进入下一轮（第三轮的最终名次才是赛季名次）。
// 引擎的 `LeagueCompetition.standings` 是整季累加的（3 个单循环 = 每队 15 场，
// 实测 S组 6 队各 6-9/13-2 这种），所以必须在轮次边界把它清零。
// 边界 = 场上打完的场次数跨过 15 的整数倍（一个 6 队单循环 = 15 场，9 轮 × 5 槽
// 里前 15 场就是第一轮）。清零前先把那张表**快照**下来（= 该轮最终名次，
// 重分组和季后赛要用），快照存在 mod 存档命名空间里，跨读档不丢。
//
// ⚠️ 这同时是一个**安全性实验**：坑#7 记的是「改 standings 会卡死」，但那次是
// 跨 competition 的假说。这里只在同一个 competition 自己的 standings 上写，
// 且只在轮次边界写一次（幂等）。若卡死，把 ROUND_RESET 改成 false 重编即可。
const ROUND_RESET: bool = true;
/// 一个 6 队单循环 = 15 场。
const RR_PER_ROUND: usize = 15;
/// 45 场 / 15 = 3 轮。
const RR_TOTAL_ROUNDS: usize = 3;

/// 该 competition 前 45 场里已打完（running_state 含 "End"）的场次数。
fn rr_played(ctx: &StableServerCtx<'_>, mids: &[usize]) -> usize {
    mids.iter().filter(|m| is_played(ctx, **m)).count()
}

/// standings 按名次排序（真队优先 → 胜场 → set 差 → set 胜 → team id）。
///
/// ⚠️ 「真队优先」这一档不是可选的。CN 每个容器里 10 行有 4 行是 0-0 的挂名队
/// （DSM/YTG/SDG/HZ…），它们一场没打却和打完 5 场的真队同表比较。只按胜场排的话，
/// 一支 0-5 的真队会被 4 支 0-0 挂名队挤到第 10 名，而 `po_plan` 取前 6 名进
/// 季后赛 —— 于是挂名队直接占掉第 6 名以后的席位，混进淘汰赛。
/// （2026-11-01 实测：S 组 #5 Hero 2-3、#6-#9 全是 0-0 挂名、#10 DRG 0-5。）
///
/// 判定用名单白名单（`is_filler_team`），不看战绩：真队哪怕 0-5 也排在挂名队前面。
fn standings_ranked(ctx: &StableServerCtx<'_>, cid: usize) -> Vec<StandRow> {
    let json = ctx
        .record_get_json(RecordKindV1::LeagueCompetition, cid, "standings")
        .unwrap_or_default();
    let mut rows = parse_standings(&json);
    let filler: HashMap<usize, bool> = rows
        .iter()
        .map(|r| (r.team, is_filler_team(&team_name(ctx, r.team))))
        .collect();
    rank_rows(&mut rows, &filler);
    rows
}

/// `standings_ranked` 的排序本体，抽成纯函数以便单测（不碰 ctx）。
///
/// 排序键：真队优先 → 胜场 → set 差 → set 胜 → team id。
/// ⚠️ 「真队优先」这一档不是可选的，理由见 `standings_ranked` 的文档注释。
fn rank_rows(rows: &mut [StandRow], filler: &HashMap<usize, bool>) {
    rows.sort_by(|x, y| {
        let fx = filler.get(&x.team).copied().unwrap_or(false);
        let fy = filler.get(&y.team).copied().unwrap_or(false);
        // false(真队) 排前面
        fx.cmp(&fy)
            .then(y.win.cmp(&x.win))
            .then((y.set_win - y.set_lose).cmp(&(x.set_win - x.set_lose)))
            .then(y.set_win.cmp(&x.set_win))
            .then(x.team.cmp(&y.team))
    });
}

/// 把这个 competition 的 standings 全部清零（保留原 key 集合 = 不动参赛队）。
fn zero_standings(ctx: &mut StableServerCtx<'_>, cid: usize) -> bool {
    let json = ctx
        .record_get_json(RecordKindV1::LeagueCompetition, cid, "standings")
        .unwrap_or_default();
    let mut rows = parse_standings(&json);
    if rows.is_empty() {
        return false;
    }
    rows.sort_by_key(|r| r.team);
    let body = rows
        .iter()
        .map(|r| {
            format!(
                "\"{}\":{{\"assist\":0,\"death\":0,\"kill\":0,\"lose\":0,\"set_lose\":0,\"set_win\":0,\"win\":0}}",
                r.team
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    rec_set_json(ctx,
        RecordKindV1::LeagueCompetition,
        cid,
        "standings",
        &format!("{{{}}}", body),
    )
}

/// 轮次边界检查：每打满 15 场进入下一轮 → 快照旧表 + 清零新轮。
/// 幂等：当前轮号记在 mod 存档 `rr_round_{league_type}_{cid}`，重复调用/反复读档
/// 都不会重复清（只在 round 号变大时动作一次）。首次见到（无 key）只记基线、不清，
/// 这样旧档/半截档的累加积分不会被误清。
fn maybe_reset_rounds(ctx: &mut StableServerCtx<'_>) {
    if !ROUND_RESET {
        return;
    }
    // ⚠️ 用 `sab_comps`（含赛季兜底），不是 `cn_d1_competitions`：后者靠
    // `League.competitions` 反查，实测夏季会指到上一届，导致轮次清零整季不跑。
    let Some(sc) = sab_comps(ctx) else { return };
    for cid in [sc.s, sc.a, sc.b] {
        let name = comp_league_name(ctx, cid).unwrap_or_else(|| "?".into());
        if name == "TACJ2" {
            continue; // K甲 是 10 队单循环，没有轮次
        }
        // 重分组后容器里会有「外组队」的 standings 行，真队数会 >6；只要不少于 6
        // 就仍是 R6 版式。旧档 8/3/7 版式（真队 8/3/7）只有 3~8，靠 <6 挡掉 3 队那组。
        if real_teams_in(ctx, cid).len() < 6 {
            continue;
        }
        let Some(mj) = ctx.record_get_json(RecordKindV1::LeagueCompetition, cid, "matches") else {
            continue;
        };
        let mids: Vec<usize> = parse_ids(&mj).into_iter().take(45).collect();
        if mids.len() < 45 {
            continue;
        }
        // 赛季标记 = 本容器第一场比赛 id（每赛季唯一）。用它做 key，避免下赛季
        // 复用同一个 cid 时 rr_round 已是 2、新赛季永远不清零。
        let season_tag = mids[0];
        let round = rr_played(ctx, &mids) / RR_PER_ROUND; // 0=第一轮中, 1=第二轮中...
        let key = format!("rr_round_{}", season_tag);
        let Some(prev_s) = ctx.save_get_string(&key) else {
            ctx.save_set_string(&key, &round.to_string()); // 基线：不清
            continue;
        };
        let prev: usize = prev_s.trim().parse().unwrap_or(round);
        if round <= prev {
            continue;
        }
        // ① 快照刚打完的第 prev+1 轮最终名次（清零前的表就是它）
        let ranked = standings_ranked(ctx, cid);
        let snap = ranked
            .iter()
            .enumerate()
            .map(|(i, r)| format!("{}.{}({}-{})", i + 1, team_name(ctx, r.team), r.win, r.lose))
            .collect::<Vec<_>>()
            .join(" >> ");
        ctx.save_set_string(&format!("rr_snap_{}_{}", season_tag, prev + 1), &snap);
        // ①b 机器可读的本轮名次（只含真正打了这轮的 6 队：15 场 = 每队 5 场）。
        // 重分组要用它 —— 清零之后 standings 就没了，且容器里还有挂名/外组 0-0 行。
        let rank_ids = ranked
            .iter()
            .filter(|r| r.win + r.lose >= 5)
            .map(|r| r.team.to_string())
            .collect::<Vec<_>>()
            .join(",");
        ctx.save_set_string(&format!("rr_rank_{}_{}", season_tag, prev + 1), &rank_ids);
        // ② 第三轮打完 = 常规赛结束：名次要留给赛季末升降级，**不能清零**。
        //    第 1、2 轮边界（15/30 场）才清零进入下一轮；45 场只快照。
        if round >= RR_TOTAL_ROUNDS {
            ctx.save_set_string(&format!("rr_done_{}", season_tag), "1");
            ctx.save_set_string(&key, &round.to_string());
            continue;
        }
        // ③ 清零进入新一轮
        let ok = zero_standings(ctx, cid);
        ctx.save_set_string(
            &format!("rr_zero_{}_{}", season_tag, round),
            if ok { "ok" } else { "FAIL" },
        );
        ctx.save_set_string(&key, &round.to_string());
    }
}

// ============================ 重分组（实验） ============================
// 三轮之间的两次重分组：
//   ① 15 场后（第 1 轮结束）：每组前2→新S、3-4→新A、5-6→新B（纯名次，全量重排）
//   ② 30 场后（第 2 轮结束）：S后2↔A前2、A后2↔B前2（卡位赛，只动 4 队）
// 新组的 15 场写进对应角色容器的下一段槽位（15-29 / 30-44）。
//
// ⚠️ 这是本 mod 第一次把**别的 competition 的队**放进一个容器的 matches 数组。
// 坑#7 的卡死只验证过跨 competition 改 standings；这里只改 Match.team1/team2
// （同容器内改写已验证安全，R6 45/45），standings 交给引擎自己按比赛结果生长。
// 真正要观察的是：引擎给外组队记分时会不会卡死 / 会不会新增 standings 行。
//
// 三组进度不同步（B 组日历比 S/A 晚 4 天），而重分组需要三组同轮名次，所以
// 赛季初会把 A/B 日期对齐到 S、并把第 2/3 段后移 REGROUP_GAP_DAYS 天，
// 保证「三组都过边界 → 有缓冲时间重写下一段 → 下一段才开打」。
const REG_GROUP_EXPERIMENT: bool = true;
const REGROUP_GAP_DAYS: i64 = 5;

/// 第二轮结束用**真打的 BO7 卡位赛**决定第三轮分组（而不是直接按名次搬）。
///   ① 30 场边界先按名次写一套「临时第三轮分组」（保证第三轮 3/17 能正常开打），
///   ② 同时从 2099 孤儿 Match 里借 4 场，改成 BO7（need_win=4）排在 3/12–3/15，
///      追加到 S 容器的 matches 数组尾部（索引 45..48，不影响 45 场正赛），
///   ③ 4 场都 End 后从 Match.running_state.End 里读 winner/比分，
///      若第三轮一场未打就重写 30-44 槽位 + 搬队 + 重写积分表；否则保留临时分组。
const CARD_MATCHES: bool = true;
const CARD_NEED_WIN: i64 = 4;

/// 已打完的轮次 Match 标记 is_practice=true，尝试让联赛/队伍赛程页不再显示
/// 旧组对阵（若引擎不过滤，至少不影响比赛结果）。
const HIDE_PLAYED_PHASES: bool = true;

/// 积分表只保留 6 真队（删掉 4 个挂名队行）。若引擎因缺行出问题，改成 false
/// 并把旧 DLL 换回来即可。
const STRIP_FILLERS: bool = true;

/// 常规赛 45 场打完后，把 4 个挂名队补回积分表（引擎季后赛 8 队签表需要 8 行）。
/// 赛季中（含第三轮）积分表始终只有 6 真队。
const RESTORE_FILLERS_AFTER_REGULAR: bool = true;

/// 重分组时是否把队伍**真正搬进新联赛**（路 B）：
///   - 改 `Team.league_id`（队页面/联赛归属跟着变）
///   - 重写三个容器的 `standings` key 集合（积分表显示新组的 6 真队 + 原 4 挂名）
/// 只改 Match 的「路 A」UI 会一直显示老分组，所以默认关着，等跨 competition
/// 比赛实测通过后再开。开了之后每轮分组会保留到下赛季（make_sab_r6 按 league_id 走）。
const MOVE_TEAMS_EXPERIMENT: bool = true;

fn is_leap_year(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

fn days_in_month(y: i64, m: i64) -> i64 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => if is_leap_year(y) { 29 } else { 28 },
        _ => 30,
    }
}

fn add_days(mut y: i64, mut m: i64, mut d: i64, mut n: i64) -> (i64, i64, i64) {
    while n > 0 {
        d += 1;
        if d > days_in_month(y, m) {
            d = 1;
            m += 1;
            if m > 12 {
                m = 1;
                y += 1;
            }
        }
        n -= 1;
    }
    // 负数必须支持：卡位赛日期 = 第三轮首场 - 4 天。旧实现 while n>0 直接跳过，
    // 导致 -4 天变成当天 → 卡位赛排到第三轮同一天（3/17），只打了 1 场就被放弃。
    while n < 0 {
        d -= 1;
        if d < 1 {
            m -= 1;
            if m < 1 {
                m = 12;
                y -= 1;
            }
            d = days_in_month(y, m);
        }
        n += 1;
    }
    (y, m, d)
}

fn day_ymd(date: &str) -> Option<(i64, i64, i64)> {
    let dp = date.split('T').next()?;
    let mut it = dp.split('-');
    Some((
        it.next()?.parse().ok()?,
        it.next()?.parse().ok()?,
        it.next()?.parse().ok()?,
    ))
}

fn shift_day(date: &str, n: i64) -> String {
    match day_ymd(date) {
        Some((y, m, d)) => {
            let (y2, m2, d2) = add_days(y, m, d, n);
            format!("{:04}-{:02}-{:02}", y2, m2, d2)
        }
        None => date.to_string(),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct SabComps {
    s: usize,
    a: usize,
    b: usize,
}

/// 当前赛季活跃的 S/A/B 三个 competition id（TACC/TACC2/TACJ）。
fn sab_comps(ctx: &StableServerCtx<'_>) -> Option<SabComps> {
    if let Some(v) = lock_tick().sab {
        return v;
    }
    let v = sab_comps_uncached(ctx);
    lock_tick().sab = Some(v);
    v
}

fn sab_comps_uncached(ctx: &StableServerCtx<'_>) -> Option<SabComps> {
    let (mut s, mut a, mut b) = (None, None, None);
    for cid in cn_d1_competitions(ctx) {
        match comp_league_name(ctx, cid).as_deref() {
            Some("TACC") => s = Some(cid),
            Some("TACC2") => a = Some(cid),
            Some("TACJ") => b = Some(cid),
            _ => {}
        }
    }
    let found = match (s, a, b) {
        (Some(s), Some(a), Some(b)) => Some(SabComps { s, a, b }),
        _ => None,
    };
    // 快路径：反查出来的三届都还在打（45 场没打完）→ 直接信，不做活体扫描。
    // 绝大多数 tick 走这里，避免每 tick 都扫一遍全部 LeagueCompetition。
    if let Some(f) = found {
        let f_over = comp_mids(ctx, f.s).map_or(true, |v| season_over(ctx, &v));
        if !f_over {
            return Some(f);
        }
    }
    // ⚠️ 兜底：`cn_d1_competitions` 靠 `League.competitions` 反查容器。实测 2026-07-28
    // 的存档里夏季赛 12 个容器已经建好（45 场、日期 7/29 起），但这条反查结果还停在
    // 春季 —— 于是抽签/摘挂名/轮次/重分组/季后赛**全部第一行就 return**，夏季赛
    // 整套 SAB 逻辑一次没跑（存档里没有任何以夏季首场 id 为标记的键，`sab_seed_type`
    // 仍是 Spring）。所以反查结果不能当唯一真相。
    //
    // 判定规则：反查出来的那届如果 45 场已全部打完，就改用「球队归属」活体识别；
    // 活体那届也打完了才回头看谁更新 —— 只信「赛季是否还在进行」，不信反查时效性。
    let live = sab_comps_live(ctx);
    match (found, live) {
        (None, live) => live,
        (Some(f), None) => Some(f),
        (Some(f), Some(l)) => {
            let l_over = comp_mids(ctx, l.s).map_or(true, |v| season_over(ctx, &v));
            let pick = if !l_over || l.s > f.s { l } else { f };
            Some(pick)
        }
    }
}

/// 这个容器的前 45 场是否已经全部打完（= 赛季结束）。
fn season_over(ctx: &StableServerCtx<'_>, mids: &[usize]) -> bool {
    let end = mids.len().min(45);
    end > 0 && mids[..end].iter().all(|m| is_played(ctx, *m))
}

/// 按联赛名给 TACC/TACC2/TACJ 各挑一个「当前赛季」容器。
///
/// ⚠️ 不能用 `comp_league_name`（它本身就是 `League.competitions` 反查）——
/// 那条反查正是失效的那一环。这里改用**球队归属**：每个 Team 记录有 `league_id`，
/// 联赛记录有 `name`，所以「容器里多数球队的 league_id 指向哪个联赛」就能确定
/// 它是 S/A/B 里的哪一个。这条链完全不碰 `League.competitions`。
///
/// 优先级：0 = 未 finalize 且 45 场还没打完（正在进行的赛季）
///         1 = 未 finalize 但 45 场已打完（刚打完、还没滚动）
///         2 = 已 finalize
fn sab_comps_live(ctx: &StableServerCtx<'_>) -> Option<SabComps> {
    // 联赛名 → league id（S/A/B/K甲）。
    let mut lid_of: HashMap<&'static str, usize> = HashMap::new();
    for name in ["TACC", "TACC2", "TACJ"] {
        if let Some(lid) = league_id_by_name(ctx, name) {
            lid_of.insert(name, lid);
        }
    }
    if lid_of.len() < 3 {
        return None;
    }
    let mut best: [Option<(usize, u8)>; 3] = [None, None, None]; // (cid, 优先级)
    for cid in ctx.record_ids(RecordKindV1::LeagueCompetition) {
        let Some(mids) = comp_mids(ctx, cid) else { continue };
        if mids.len() < 45 {
            continue; // 不是完整赛程的容器（老档残留 / 空壳）
        }
        // 容器归属：standings 里球队的 league_id 众数。
        let Some(json) = ctx.record_get_json(RecordKindV1::LeagueCompetition, cid, "standings")
        else {
            continue;
        };
        let mut votes: HashMap<&'static str, usize> = HashMap::new();
        for row in parse_standings(&json) {
            let Some(tl) = team_league(ctx, row.team) else { continue };
            for (name, &lid) in &lid_of {
                if lid == tl {
                    *votes.entry(name).or_insert(0) += 1;
                }
            }
        }
        let Some((name, _)) = votes.into_iter().max_by_key(|(_, n)| *n) else {
            continue;
        };
        let idx = match name {
            "TACC" => 0,
            "TACC2" => 1,
            "TACJ" => 2,
            _ => continue,
        };
        let fin = is_finalized(ctx, cid);
        let done = season_over(ctx, &mids);
        let rank: u8 = match (fin, done) {
            (false, false) => 0,
            (false, true) => 1,
            (true, _) => 2,
        };
        let better = match best[idx] {
            None => true,
            Some((old, old_rank)) => rank < old_rank || (rank == old_rank && cid > old),
        };
        if better {
            best[idx] = Some((cid, rank));
        }
    }
    Some(SabComps {
        s: best[0]?.0,
        a: best[1]?.0,
        b: best[2]?.0,
    })
}

/// `LeagueCompetition.finalized`。赛季末本 mod 会强制 finalize A/B。
fn is_finalized(ctx: &StableServerCtx<'_>, cid: usize) -> bool {
    ctx.record_get_json(RecordKindV1::LeagueCompetition, cid, "finalized")
        .map(|s| s.trim() == "true")
        .unwrap_or(false)
}

/// 把「当前到底选中了哪三个容器、为什么」写进 mod 存档键 `kpl_diag_season`。
/// 静默失效是这套 mod 的顽疾：抽签/摘挂名/轮次/重分组全靠这几个 id，
/// 一旦选错就整季不生效且不留痕迹。每次 on_server_start 落一条，
/// 读档后直接看这个键就知道模组认的是哪一届赛季。
fn diag_season(ctx: &mut StableServerCtx<'_>) {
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
    // 只有实测才知道。这里把前三支真队的原始值写进诊断键 —— 若全是 None，
    // 说明发奖那条路根本走不通（而不是「发了没到账」）。
    out.push_str("资金字段探针 total_balance：\n");
    for &t in all_real_kpl_team_ids(ctx).iter().take(3) {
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
const DUMP_CUPS: bool = true;
/// 诊断文件路径。玩家自己本机跑，写桌面和旧版 dump 一致，方便直接打开。
const CUPS_DUMP_PATH: &str = "C:/Users/Y/Desktop/kpl_sab_cups.txt";
/// 单份 JSON 片段截断长度：`groups` / `statistics` 可能很长，截断只影响可读性。
const CUPS_JSON_CAP: usize = 6000;
/// 整份文件上限，防止某份存档写出几十 MB。
const CUPS_FILE_CAP: usize = 900_000;

/// 按字符边界截断（`truncate` 落在 UTF-8 中间会 panic）。
fn clip_chars(s: &str, cap: usize) -> String {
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
fn cup_match_line(ctx: &StableServerCtx<'_>, mid: usize) -> String {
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
fn cup_probe_fields(ctx: &StableServerCtx<'_>, kind: RecordKindV1, id: usize, names: &[&str]) -> String {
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
fn dump_cups(ctx: &mut StableServerCtx<'_>) {
    if !DUMP_CUPS {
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

    write_cup_dump(ctx, &out);
}

/// 杯赛状态的**便宜签名**：只数「每个杯赛 finalize 了没 + 打了几场」，
/// 不读 `groups` / `statistics` 那种大 JSON。用来判断要不要重新 dump。
///
/// 为什么需要它：大师赛 5 月底才开打、6 月底才出结果，而玩家通常是赛季中间读档
/// 进游戏的。只在 `on_server_start` dump 一次，拿到的很可能是「还没抽签」的空记录，
/// 那份文件不能回答「谁进了大师赛前几名」。所以每次有 MatchFinished / SeasonRollover
/// 时比一次签名，一旦杯赛状态变了就重新落盘。
fn cup_signature(ctx: &StableServerCtx<'_>) -> String {
    let mut cids = ctx.record_ids(RecordKindV1::TournamentCompetition);
    cids.sort_unstable();
    let mut s = String::new();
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

/// tick 路径上的调用点：签名变了才重新 dump。
fn maybe_dump_cups(ctx: &mut StableServerCtx<'_>) {
    if !DUMP_CUPS {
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
fn write_cup_dump(ctx: &mut StableServerCtx<'_>, out: &str) {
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

/// 同上，但不看 finalized。16 场季后赛打完后本 mod 会强制 finalize A/B 容器，
/// 之后 `cn_d1_competitions`（只收未 finalize 的）里就没有 A/B 了，
/// `sab_comps` 随即返回 None。同名的只取 id 最大的（最新一届）。
fn sab_comps_all(ctx: &StableServerCtx<'_>) -> Option<SabComps> {
    if let Some(v) = lock_tick().sab_all {
        return v;
    }
    let v = sab_comps_all_uncached(ctx);
    lock_tick().sab_all = Some(v);
    v
}

fn sab_comps_all_uncached(ctx: &StableServerCtx<'_>) -> Option<SabComps> {
    // 活体识别优先（不碰 `League.competitions` 反查，那条链会停在上一届赛季）。
    // 只有活体识别失败（联赛名/球队归属都对不上）才退回按名字取最大 id。
    if let Some(live) = sab_comps_live(ctx) {
        return Some(live);
    }
    let (mut s, mut a, mut b) = (None, None, None);
    for cid in ctx.record_ids(RecordKindV1::LeagueCompetition) {
        let slot = match comp_league_name(ctx, cid).as_deref() {
            Some("TACC") => &mut s,
            Some("TACC2") => &mut a,
            Some("TACJ") => &mut b,
            _ => continue,
        };
        *slot = Some((*slot).map_or(cid, |old: usize| old.max(cid)));
    }
    Some(SabComps { s: s?, a: a?, b: b? })
}

fn comp_mids(ctx: &StableServerCtx<'_>, cid: usize) -> Option<Vec<usize>> {
    if let Some(v) = lock_tick().comp_mids.get(&cid).cloned() {
        return v;
    }
    let v = ctx
        .record_get_json(RecordKindV1::LeagueCompetition, cid, "matches")
        .map(|mj| parse_ids(&mj));
    lock_tick().comp_mids.insert(cid, v.clone());
    v
}

/// 赛季初（三组一场未打）重排三组日期：
///   - 每个容器每天只打 1 场（原来 5 槽挤在 3 天里，会出现同队一天两赛）
///   - 第 1/2/3 段之间各休 REGROUP_GAP_DAYS 天，给重分组留缓冲 + 给队伍休息
///   - 三个容器用同一天（S 组第 1 场的日期为基准），只是开赛时刻错开
/// 幂等：日期直接从 S 组第 1 场的日期推出来，重复执行结果相同。
fn maybe_normalize_dates(ctx: &mut StableServerCtx<'_>) {
    if !REG_GROUP_EXPERIMENT {
        return;
    }
    let Some(c) = sab_comps(ctx) else { return };
    let mut mids: Vec<Vec<usize>> = Vec::new();
    for cid in [c.s, c.a, c.b] {
        let Some(v) = comp_mids(ctx, cid) else { return };
        if v.len() < 45 {
            return;
        }
        // 只对新赛季（一场未打）做，避免把进行中的日程打乱
        if v[..45].iter().any(|m| is_played(ctx, *m)) {
            return;
        }
        mids.push(v);
    }
    let base_date = match_date(ctx, mids[0][0]);
    if base_date.is_empty() {
        return;
    }
    let base_day = base_date.split('T').next().unwrap_or(&base_date).to_string();

    // 每个容器的开赛时刻（保持原版的黄金档：A 下午、S 傍晚、B 晚上）
    let times = ["17:00:00", "14:00:00", "21:00:00"];
    for (idx, _label) in [(0usize, "S"), (1, "A"), (2, "B")] {
        for i in 0..45 {
            let seg = (i / 15) as i64;
            let offset = i as i64 + seg * REGROUP_GAP_DAYS;
            let want = format!("{}T{}", shift_day(&base_day, offset), times[idx]);
            let mid = mids[idx][i];
            let cur = match_date(ctx, mid);
            if want != cur {
                rec_set_string(ctx, RecordKindV1::Match, mid, "date", &want);
            }
        }
    }
}

/// 读某容器第 n 轮保存下来的「真实参赛 6 队名次」（逗号分隔 team id）。
fn saved_rank(ctx: &StableServerCtx<'_>, cid: usize, round: usize) -> Option<Vec<usize>> {
    let mids = comp_mids(ctx, cid)?;
    let tag = mids.first()?;
    let s = ctx.save_get_string(&format!("rr_rank_{}_{}", tag, round))?;
    let v: Vec<usize> = s
        .split(',')
        .filter_map(|x| x.trim().parse::<usize>().ok())
        .collect();
    (v.len() >= 6).then_some(v)
}

/// 按规则算出新 S/A/B 各 6 队（ranks 的输入顺序 = [S容器, A容器, B容器的名次]）。
fn new_groups(
    round: usize,
    s: &[usize],
    a: &[usize],
    b: &[usize],
) -> Option<([usize; 6], [usize; 6], [usize; 6])> {
    if s.len() < 6 || a.len() < 6 || b.len() < 6 {
        return None;
    }
    Some(if round == 1 {
        // 前三组的前2/中2/后2 → 新 S/A/B
        (
            [s[0], s[1], a[0], a[1], b[0], b[1]],
            [s[2], s[3], a[2], a[3], b[2], b[3]],
            [s[4], s[5], a[4], a[5], b[4], b[5]],
        )
    } else {
        // S后2↔A前2、A后2↔B前2
        (
            [s[0], s[1], s[2], s[3], a[0], a[1]],
            [a[2], a[3], s[4], s[5], b[0], b[1]],
            [b[2], b[3], b[4], b[5], a[4], a[5]],
        )
    })
}

/// 把 6 队单循环的 15 场按顺序写进 mids[start .. start+15]。
fn write_segment(
    ctx: &mut StableServerCtx<'_>,
    mids: &[usize],
    start: usize,
    teams: &[usize; 6],
) -> (usize, usize) {
    let flat: Vec<(usize, usize)> = rr_rounds6(teams).into_iter().flatten().collect();
    let mut ok = 0usize;
    for (k, &(x, y)) in flat.iter().enumerate().take(15) {
        if start + k < mids.len() && set_match_teams(ctx, mids[start + k], x, y) {
            ok += 1;
        }
    }
    (ok, flat.len().min(15))
}

/// 联赛名 → League id（TACC=1 / TACC2=7 / TACJ=5 ...），从 League 记录动态查，
/// 不硬编码，免得 data_setting 改顺序后搬错。
fn league_id_by_name(ctx: &StableServerCtx<'_>, name: &str) -> Option<usize> {
    if let Some(v) = lock_tick().league_by_name.get(name).copied() {
        return v;
    }
    let mut found = None;
    for lid in ctx.record_ids(RecordKindV1::League) {
        if ctx
            .record_get_string(RecordKindV1::League, lid, "name")
            .as_deref()
            == Some(name)
        {
            found = Some(lid);
            break;
        }
    }
    lock_tick().league_by_name.insert(name.to_string(), found);
    found
}

// ============================ 每档第一轮抽签 ============================
// 旧做法：分组在 data_setting 生成时就固定（gen_kpl_mod.js shuffle 一次），
// 每一档开赛后再也不会重抽。新做法：每档联赛刚建好、一场未打时，在存档里
// 把 18 支真队随机抽成 3 组 × 6（12 个挂名队 4×3 跟着走），并 push 新闻。
//   - 新档进档（首个 Spring）抽一次；
//   - 夏季赛开赛前（6/22 LeagueScheduleCreate{Summer} + StartRecruit 转会期
//     开始）再抽一次。
// 幂等：按赛季首场比赛 id 存 `draw_done_*`，只在「三容器前 45 场全都没打」时动作。
const DRAW_GROUPS: bool = true;

/// 12 个 CN 挂名队（非 KPL 真队），每组固定 4 个，不参与抽签。
const FILLER_TEAM_NAMES: &[&str] = &[
    "武汉GK", "深圳TCG", "杭州ZQ", "上海DSM",
    "南昌RF", "苏州LSG", "厦门VG", "重庆YTG",
    "成都MT", "南京HZ", "北京SDG", "天津TE",
];

fn is_filler_team(name: &str) -> bool {
    FILLER_TEAM_NAMES.contains(&name)
}

// ============================ 数据包缺失自检 ============================
// 本 mod 的队名是一份**字符串契约**：`roster_for()` 里 18 个真队名、上面 12 个
// 挂名队名，全部由数据包 `kpl_real` 写进存档。只装 kpl_sab 时中国赛区还是原版
// 英文队名（Phantom Worlords…），于是所有认队名的逻辑——抽签、分组、改名、
// 摘挂名、季后赛席位——都会在第一行 `return` 静默跳过，玩家只看到「赛制没生效」，
// 完全看不出原因（2026-11 有玩家反馈过）。
// 所以进档时数一次能认出的真队：少于 18 就推一条新闻，直接告诉他去装数据包。

/// 中国赛区里能认出的真 KPL 队数 = 装了数据包的直接证据。
/// 判定复用 `is_real_kpl`（= `roster_for` 白名单），和后面所有逻辑同一个口径，
/// 不会出现「自检说在、实际分组跳过」这种两套标准。
fn real_pack_team_count(ctx: &StableServerCtx<'_>) -> usize {
    ctx.record_ids(RecordKindV1::Team)
        .into_iter()
        .filter(|&t| is_real_kpl(&team_name(ctx, t)))
        .count()
}

fn check_data_pack(ctx: &mut StableServerCtx<'_>) {
    let n = real_pack_team_count(ctx);
    let diag = format!("kpl_real 真队数={n}（需要 >=18；0 = 数据包未装）\n");
    if ctx.save_get_string("kpl_diag_pack").as_deref() != Some(diag.as_str()) {
        ctx.save_set_string("kpl_diag_pack", &diag);
    }
    if n >= 18 {
        // 数据包在位。把提醒标记清掉：玩家以后要是把数据包关了，还会再提醒一次。
        if ctx.save_get_string("pack_missing_warned").is_some() {
            ctx.save_remove_key("pack_missing_warned");
        }
        return;
    }
    // 同一存档只提醒一次（玩家装好数据包后这条自然不再命中）。
    if ctx.save_get_string("pack_missing_warned").is_some() {
        return;
    }
    let content = "未检测到「KPL + Real LoL Teams」数据包（kpl_real）。\n\n\
        当前中国赛区仍是原版英文队名，本 mod 的抽签、分组、改名、摘挂名、季后赛\
        席位修正都不会生效 —— 因为它靠这 18 个中文队名认队。\n\n\
        请在创意工坊同时启用 kpl_real（3822160023）。\n\
        注意：队名是建档时写进存档的，**已有存档不会自动改名，需要开新档**。\n\
        只装 kpl_sab 能改的只有 BO5/BO7 局数，不会有 S/A/B 赛制。\n\n\
        Missing data mod \"KPL + Real LoL Teams\" (kpl_real). The S/A/B format \
        relies on the 18 Chinese team names it provides. Enable it from the \
        Workshop, then start a new career — team names are written at save \
        creation, so an existing save will not pick them up.";
    // 收件人：全部球队。不用 `player_team_id` —— 它的 player 下标语义没有实测过，
    // 推错队玩家就看不到；而这条新闻一个存档最多推一次，推给所有队（含 AI）
    // 的代价可以忽略，还能保证多人存档里每个玩家都收到。
    let mut pushed = false;
    for tid in ctx.record_ids(RecordKindV1::Team) {
        pushed |= ctx.news_push(tid, "KPL 数据包缺失", content, "KPL");
    }
    if pushed {
        ctx.save_set_string("pack_missing_warned", "1");
    }
}

/// 抽签用的小 RNG（xorshift64*）。没有外部 rand 依赖，用系统时间 + 进程 id 播种。
struct DrawRng(u64);

impl DrawRng {
    fn new() -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9E37_79B9_7F4A_7C15);
        Self((nanos ^ ((std::process::id() as u64) << 32) ^ 0x9E37_79B9_7F4A_7C15) | 1)
    }
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn shuffle<T>(&mut self, v: &mut [T]) {
        for i in (1..v.len()).rev() {
            let j = (self.next() % (i as u64 + 1)) as usize;
            v.swap(i, j);
        }
    }
}

/// 10 队单循环（9 轮 × 5 场 = 45 场），K甲 在抽签归位后重排赛程用。
fn rr_all_pairs(teams: &[usize]) -> Vec<(usize, usize)> {
    let n = teams.len();
    if n < 2 || n % 2 != 0 {
        return Vec::new();
    }
    let mut list = teams.to_vec();
    let mut out = Vec::with_capacity(n * (n - 1) / 2);
    for _ in 0..n - 1 {
        for i in 0..n / 2 {
            out.push((list[i], list[n - 1 - i]));
        }
        let last = list.pop().unwrap();
        list.insert(1, last);
    }
    out
}

/// 改 League.full_name 指向的 i18n key（只动显示名，不动 League.name —— 内部
/// 识别/杯赛种子都靠 name/region_id）。
fn set_league_display(ctx: &mut StableServerCtx<'_>, league_name: &str, text_key: &str) {
    if let Some(lid) = league_id_by_name(ctx, league_name) {
        let _ = rec_set_string(ctx,
            RecordKindV1::League,
            lid,
            "full_name",
            &format!("#asset/base/text/ui?league.{}", text_key),
        );
    }
}

/// 第一轮：三个容器显示「一组 / 二组 / 三组」。
fn set_round1_display(ctx: &mut StableServerCtx<'_>) {
    set_league_display(ctx, "TACC", "kplg1");
    set_league_display(ctx, "TACC2", "kplg2");
    set_league_display(ctx, "TACJ", "kplg3");
}

/// 第二轮起：显示「S组 / A组 / B组」。季后赛名由 i18n 的
/// competition_name.league_*_playoff = "KPL 季后赛" 统一提供。
fn set_sab_display(ctx: &mut StableServerCtx<'_>) {
    set_league_display(ctx, "TACC", "tacc");
    set_league_display(ctx, "TACC2", "tacc2");
    set_league_display(ctx, "TACJ", "tacj");
}

/// 纯显示层同步：按当前轮次把三容器的 `League.full_name` 对齐成
/// 「一组/二组/三组」（第一轮，<15 场）或「S组/A组/B组」（第二轮起）。
/// 不改 League.name / 赛区 / 比赛 / 积分，只改 UI 文本引用。
/// 在开服/读档、每档开赛时调用 —— 即使引擎只在读档时解析一次文本，
/// 重进存档后显示的也一定是当前轮次该有的名字。
fn sync_display_names(ctx: &mut StableServerCtx<'_>) {
    let Some(c) = sab_comps(ctx) else { return };
    let mut min_played = usize::MAX;
    for cid in [c.s, c.a, c.b] {
        let Some(v) = comp_mids(ctx, cid) else { return };
        let end = v.len().min(45);
        min_played = min_played.min(rr_played(ctx, &v[..end]));
    }
    if min_played >= RR_PER_ROUND {
        set_sab_display(ctx);
    } else {
        set_round1_display(ctx);
    }
}

/// 每档联赛刚开始（三容器前 45 场全未打）时抽签：18 真队随机分 3 组 × 6，
/// 12 挂名队 4×3；写 standings / Team.league_id，重排 K甲（防升降级留下的
/// 错位），push 新闻。实际上场的 45 场由后面的 make_sab_r6 按新分组重写。
fn maybe_draw_groups(ctx: &mut StableServerCtx<'_>) {
    if !DRAW_GROUPS {
        return;
    }
    let Some(c) = sab_comps(ctx) else { return };
    let cids = [c.s, c.a, c.b];
    let league_names = ["TACC", "TACC2", "TACJ"];
    let labels = ["一组", "二组", "三组"];
    let mut mids: Vec<Vec<usize>> = Vec::new();
    for &cid in &cids {
        let Some(v) = comp_mids(ctx, cid) else { return };
        if v.len() < 45 {
            return;
        }
        if v[..45].iter().any(|m| is_played(ctx, *m)) {
            return; // 本档已经开打，绝不重抽
        }
        mids.push(v);
    }
    let season_tag = mids[0][0];
    let done_key = format!("draw_done_{}", season_tag);
    if ctx.save_get_string(&done_key).is_some() {
        return;
    }

    let mut reals = all_real_kpl_team_ids(ctx);
    let mut fillers: Vec<usize> = ctx
        .record_ids(RecordKindV1::Team)
        .into_iter()
        .filter(|&t| is_filler_team(&team_name(ctx, t)))
        .collect();
    // 少一队就抽不了（分成 3×6 + 3×4 需要这些队）；多出来的队忽略 —— 0.7.0 的
    // Manager career 会在运行期新建/迁入球队，这里不能因为「不是正好 30 支」
    // 就静默放弃整轮抽签，否则挂名队会一直留在积分榜上。
    if reals.len() < 18 || fillers.len() < 12 {
        return;
    }

    let mut rng = DrawRng::new();
    rng.shuffle(&mut reals);
    rng.shuffle(&mut fillers);
    reals.truncate(18);
    fillers.truncate(12);

    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut fgroups: Vec<Vec<usize>> = Vec::new();
    for i in 0..3 {
        groups.push(reals[i * 6..i * 6 + 6].to_vec());
        fgroups.push(fillers[i * 4..i * 4 + 4].to_vec());
    }

    // ① 每个容器 standings = 6 真 + 4 挂，并更新 Team.league_id。
    for i in 0..3 {
        let mut rows = groups[i].clone();
        rows.extend_from_slice(&fgroups[i]);
        write_standings_raw(ctx, cids[i], &rows);
        if let Some(lid) = league_id_by_name(ctx, league_names[i]) {
            let lid = lid.to_string();
            for &t in &rows {
                rec_set_json(ctx, RecordKindV1::Team, t, "league_id", &lid);
            }
        }
    }

    // ② K甲 归位：引擎原生升降级可能把真队降进 K甲、把青训队升进 S/A/B。
    //    只把**既不是 18 真队、也不是 12 挂名、而且在 S/A/B 里**的 CN 队放回 K甲。
    //
    //    ⚠️ 从 K甲 里捞队这一步必须收窄：0.7.0 的 `Expansion` 开档模式会在二级
    //    联赛新建一支空阵容球队，它同样不在这两份名单里。旧写法「非真非挂就归位」
    //    会把玩家自己的新队直接踢进 K甲。
    let cn_lids: Vec<usize> = ["TACC", "TACC2", "TACJ", "TACJ2"]
        .iter()
        .filter_map(|n| league_id_by_name(ctx, n))
        .collect();
    let sab_lids: Vec<usize> = ["TACC", "TACC2", "TACJ"]
        .iter()
        .filter_map(|n| league_id_by_name(ctx, n))
        .collect();
    let kgl_lid = league_id_by_name(ctx, "TACJ2");
    let assigned: HashSet<usize> = reals.iter().chain(fillers.iter()).copied().collect();
    if let Some(kgl_lid) = kgl_lid {
        for t in ctx.record_ids(RecordKindV1::Team) {
            if assigned.contains(&t) {
                continue;
            }
            let lid = ctx
                .record_get_json(RecordKindV1::Team, t, "league_id")
                .and_then(|j| j.trim().parse::<usize>().ok());
            // 只处理「占着 S/A/B 席位但不是本 mod 认得的队」；已经在 K甲 的
            // 队（含玩家的 Expansion 新队、以及原版青训队）保持原样。
            if !lid.map(|l| sab_lids.contains(&l)).unwrap_or(false) {
                continue;
            }
            if !cn_lids.contains(&lid.unwrap_or(0)) {
                continue;
            }
            let name = team_name(ctx, t);
            if !is_real_kpl(&name) && !is_filler_team(&name) {
                let _ = rec_set_json(
                    ctx,
                    RecordKindV1::Team,
                    t,
                    "league_id",
                    &kgl_lid.to_string(),
                );
            }
        }
    }

    // ③ K甲 的 standings / 赛程也按归位后的 10 队重写（若发生过升降级，原
    //    competition 里可能混进真队/丢了青训队）。
    for cid in cn_d1_competitions(ctx) {
        if comp_league_name(ctx, cid).as_deref() != Some("TACJ2") {
            continue;
        }
        let Some(kgl_lid) = kgl_lid else { break };
        let mut kgl: Vec<usize> = ctx
            .record_ids(RecordKindV1::Team)
            .into_iter()
            .filter(|&t| {
                !is_real_kpl(&team_name(ctx, t))
                    && !is_filler_team(&team_name(ctx, t))
                    && ctx
                        .record_get_json(RecordKindV1::Team, t, "league_id")
                        .and_then(|j| j.trim().parse::<usize>().ok())
                        == Some(kgl_lid)
            })
            .collect();
        kgl.sort_unstable();
        if kgl.len() == 10 {
            write_standings_raw(ctx, cid, &kgl);
            if let Some(m) = comp_mids(ctx, cid) {
                for (k, &(a, b)) in rr_all_pairs(&kgl).iter().enumerate().take(45) {
                    if k < m.len() {
                        set_match_teams(ctx, m[k], a, b);
                    }
                }
            }
        }
        break;
    }

    // ④ 第一轮显示名 + 新闻（全体 18 真队）。
    set_round1_display(ctx);
    let ty = ctx
        .record_get_string(RecordKindV1::LeagueCompetition, c.s, "league_type")
        .unwrap_or_default();
    let split = if ty.to_lowercase().contains("summer") {
        "夏季赛"
    } else {
        "春季赛"
    };
    let title = format!("KPL {}第一轮抽签", split);
    let mut content = format!("KPL {}第一轮抽签结果（每组 6 队，组内单循环）：\n", split);
    for i in 0..3 {
        let names: Vec<String> = groups[i].iter().map(|&t| team_name(ctx, t)).collect();
        content.push_str(&format!("{}：{}\n", labels[i], names.join("、")));
    }
    content.push_str("第一轮结束后按名次重新分为 S组 / A组 / B组。\n");
    for tid in all_real_kpl_team_ids(ctx) {
        ctx.news_push(tid, &title, &content, "KPL");
    }
    ctx.save_set_string(&done_key, "1");
}

/// 取 standings 里某队的**原始成绩对象**（保留 kill/death/assist 等所有字段，
/// 重新写回时不会丢统计）。
fn standings_entry_json(json: &str, tid: usize) -> Option<String> {
    let needle = format!("\"{}\":", tid);
    let pos = json.find(&needle)?;
    let after_key = pos + needle.len();
    let rest = &json[after_key..];
    let brace = rest.find('{')?;
    let start = after_key + brace;
    let b = json.as_bytes();
    let mut depth = 0usize;
    let mut end = start;
    while end < b.len() {
        match b[end] {
            b'{' => depth += 1,
            b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
        end += 1;
    }
    (end < b.len()).then(|| json[start..=end].to_string())
}

/// 按给定的 team id 顺序重写 standings（成绩对象原样保留；新队用 0-0）。
fn write_standings_raw(ctx: &mut StableServerCtx<'_>, cid: usize, ids: &[usize]) -> bool {
    if ids.is_empty() {
        return false;
    }
    let old = ctx
        .record_get_json(RecordKindV1::LeagueCompetition, cid, "standings")
        .unwrap_or_default();
    let zero = "{\"assist\":0,\"death\":0,\"kill\":0,\"lose\":0,\"set_lose\":0,\"set_win\":0,\"win\":0}";
    let body = ids
        .iter()
        .map(|&t| {
            let obj = standings_entry_json(&old, t).unwrap_or_else(|| zero.to_string());
            format!("\"{}\":{}", t, obj)
        })
        .collect::<Vec<_>>()
        .join(",");
    rec_set_json(ctx,
        RecordKindV1::LeagueCompetition,
        cid,
        "standings",
        &format!("{{{}}}", body),
    )
}

/// 容器里现有的挂名队（非 KPL 真队）。
fn filler_teams_in(ctx: &StableServerCtx<'_>, cid: usize) -> Vec<usize> {
    let mut out = Vec::new();
    if let Some(j) = ctx.record_get_json(RecordKindV1::LeagueCompetition, cid, "standings") {
        for r in parse_standings(&j) {
            if !is_real_kpl(&team_name(ctx, r.team)) {
                out.push(r.team);
            }
        }
    }
    out.sort_unstable();
    out
}

/// 本容器的 4 个挂名队：优先读赛季初存下的 `rr_fillers_*`；没有就按
/// 「非真队 + Team.league_id == 本容器联赛」动态找。
fn filler_ids_for(
    ctx: &StableServerCtx<'_>,
    cid: usize,
    label: &str,
    tag: usize,
) -> Vec<usize> {
    if let Some(s) = ctx.save_get_string(&format!("rr_fillers_{}_{}", tag, label)) {
        let ids: Vec<usize> = s
            .split(',')
            .filter_map(|x| x.trim().parse().ok())
            .collect();
        if ids.len() >= 4 {
            return ids;
        }
    }
    let from_rows = filler_teams_in(ctx, cid);
    if from_rows.len() >= 4 {
        return from_rows;
    }
    let Some(lid) = comp_league_name(ctx, cid).and_then(|n| league_id_by_name(ctx, &n)) else {
        return Vec::new();
    };
    let mut out: Vec<usize> = ctx
        .record_ids(RecordKindV1::Team)
        .into_iter()
        .filter(|&t| {
            !is_real_kpl(&team_name(ctx, t))
                && ctx
                    .record_get_json(RecordKindV1::Team, t, "league_id")
                    .and_then(|j| j.trim().parse::<usize>().ok())
                    == Some(lid)
        })
        .collect();
    out.sort_unstable();
    out
}

/// 把 S/A/B 积分表里的挂名队行删掉（只留 6 真队）。幂等；第一次删时把 4 个
/// 挂名队 id 存进 `rr_fillers_*`，赛季末补回季后赛签表用。
fn strip_fillers(ctx: &mut StableServerCtx<'_>, cid: usize, label: &str, tag: usize) -> usize {
    if !STRIP_FILLERS {
        return 0;
    }
    let json = ctx
        .record_get_json(RecordKindV1::LeagueCompetition, cid, "standings")
        .unwrap_or_default();
    let rows = parse_standings(&json);
    if rows.is_empty() {
        return 0;
    }
    let mut real: Vec<usize> = Vec::new();
    let mut fill: Vec<usize> = Vec::new();
    for r in &rows {
        if is_real_kpl(&team_name(ctx, r.team)) {
            real.push(r.team);
        } else {
            fill.push(r.team);
        }
    }
    if !fill.is_empty() {
        ctx.save_set_string(
            &format!("rr_fillers_{}_{}", tag, label),
            &fill.iter().map(|t| t.to_string()).collect::<Vec<_>>().join(","),
        );
    }
    if real.len() == 6 && rows.len() > 6 {
        write_standings_raw(ctx, cid, &real);
        return rows.len() - 6;
    }
    0
}

fn strip_fillers_all(ctx: &mut StableServerCtx<'_>) {
    let Some(c) = sab_comps(ctx) else { return };
    let Some(tag) = comp_mids(ctx, c.s).and_then(|v| v.first().copied()) else {
        return;
    };
    for (label, cid) in [("S", c.s), ("A", c.a), ("B", c.b)] {
        strip_fillers(ctx, cid, label, tag);
    }
}

/// 45 场常规赛全部打完后，把 4 个挂名队 0-0 补回积分表。
/// 引擎季后赛是 8 队签表，只有 6 行时可能取不到第 7/8 名。
fn maybe_restore_fillers(ctx: &mut StableServerCtx<'_>) {
    if !RESTORE_FILLERS_AFTER_REGULAR {
        return;
    }
    let Some(c) = sab_comps(ctx) else { return };
    let Some(tag) = comp_mids(ctx, c.s).and_then(|v| v.first().copied()) else {
        return;
    };
    for (label, cid) in [("S", c.s), ("A", c.a), ("B", c.b)] {
        let Some(v) = comp_mids(ctx, cid) else { continue };
        if v.len() < 45 || v[..45].iter().any(|m| !is_played(ctx, *m)) {
            continue;
        }
        let rows = ctx
            .record_get_json(RecordKindV1::LeagueCompetition, cid, "standings")
            .map(|j| parse_standings(&j))
            .unwrap_or_default();
        if rows.len() >= 10 {
            continue;
        }
        // 引擎 finalize 时可能把积分表压回只剩季后赛球队（S/A 混编的容器甚至只剩
        // 两三行）。国际杯抽签按「每个联赛前 4」凑 16 队种子池，行数不足会让某个
        // 池子凑不满 4 队，抽签的兜底分配就会越界崩溃。所以只要常规赛 45 场打完，
        // 每天都把该联赛的 10 队补齐（原有行和战绩原样保留，缺的队补 0-0）。
        let mut ids: Vec<usize> = standings_ranked(ctx, cid)
            .iter()
            .map(|r| r.team)
            .collect();
        if let Some(lid) = comp_league_name(ctx, cid).and_then(|n| league_id_by_name(ctx, &n)) {
            let mut real: Vec<usize> = ctx
                .record_ids(RecordKindV1::Team)
                .into_iter()
                .filter(|&t| {
                    is_real_kpl(&team_name(ctx, t))
                        && ctx
                            .record_get_json(RecordKindV1::Team, t, "league_id")
                            .and_then(|j| j.trim().parse::<usize>().ok())
                            == Some(lid)
                })
                .collect();
            real.sort_unstable();
            for t in real {
                if !ids.contains(&t) {
                    ids.push(t);
                }
            }
        }
        for f in filler_ids_for(ctx, cid, label, tag) {
            if !ids.contains(&f) {
                ids.push(f);
            }
        }
        if ids.len() > rows.len() {
            ids.truncate(10);
            write_standings_raw(ctx, cid, &ids);
        }
    }
}

/// 只认 `{"Normal":id}` 这种已经落地的队伍引用。`CompetitionRank` / `LeagueRank`
/// 里也带数字，但那是容器 id/名次，不是队伍 id，不能混用。
fn concrete_team(ctx: &StableServerCtx<'_>, mid: usize, field: &str) -> Option<usize> {
    let j = match_side(ctx, mid, field)?;
    let p = j.find("\"Normal\"")?;
    parse_ids(&j[p..]).first().copied()
}

/// 国际杯抽签前，把 B 组被清空的 8 个季后赛槽位补成 8 场**已打完**的比赛。
///
/// 背景：B 组第二轮后全淘汰，我们把它本来的 8 个季后赛槽清空了（见 maybe_playoffs）。
/// 引擎在联赛 finalize 时按 playoffs 算最终名次；空数组算不出名次，JP（TACJ）赛区
/// 在国际杯种子分配里就一个队都取不到。5/4 的抽签把三个赛区的种子拼成 16 队池，
/// 少 2 队时最后一池只有 2 队，兜底分配越界崩溃（index out of bounds: len 2 index 2）。
///
/// 修法：借用 B 组常规赛里已经打完的比赛当季后赛槽位。这些比赛本来就在积分表里，
/// 只是多挂一个引用；8 个季后赛日（4/16..5/3）都已经过去，引擎不会重打 End 的比赛，
/// 也不会把日期在过去的比赛排进赛程。槽位优先覆盖 B 组 6 支真队（挂名队本来
/// 一场没打，引擎会按积分表把它们排在名次表后面），让 finalize 至少能算出
/// 「季后赛参赛队」这一段名次，不再返回空名次表。
fn maybe_fill_b_playoffs(ctx: &mut StableServerCtx<'_>) {
    // B 一旦被 finalize，`sab_comps`（只看未 finalize 的容器）就返回 None。
    // 赛季末重读档时正是这个状态，必须走 `sab_comps_all` 才能继续补槽。
    let Some(c) = sab_comps(ctx).or_else(|| sab_comps_all(ctx)) else {
        return;
    };
    let Some(mids) = comp_mids(ctx, c.b) else { return };
    if mids.len() < 45 || mids[..45].iter().any(|m| !is_played(ctx, *m)) {
        return;
    }
    // 赛季末再补：至少 4 个季后赛日打完之后。太早补会让 B 组的季后赛页
    // 在季后赛期间显示 8 场常规赛。
    let sp = comp_playoff_ids(ctx, c.s).unwrap_or_default();
    if sp.iter().filter(|m| is_played(ctx, **m)).count() < 4 {
        return;
    }
    let Some(name) = comp_league_name(ctx, c.b) else { return };
    let Some(lid) = league_id_by_name(ctx, &name) else { return };
    let teams: Vec<usize> = ctx
        .record_ids(RecordKindV1::Team)
        .into_iter()
        .filter(|&t| {
            ctx.record_get_json(RecordKindV1::Team, t, "league_id")
                .and_then(|j| j.trim().parse::<usize>().ok())
                == Some(lid)
        })
        .collect();
    if teams.len() < 10 {
        return;
    }
    let mut po = comp_playoff_ids(ctx, c.b).unwrap_or_default();
    // 引擎若已经塞了槽位，只补到 8 个，不动原有的。
    let target = 8usize;
    if po.len() >= target {
        return;
    }
    let candidates: Vec<usize> = mids[..45]
        .iter()
        .copied()
        .filter(|m| !po.contains(m) && is_played(ctx, *m))
        .filter(|m| {
            matches!(
                (concrete_team(ctx, *m, "team1"), concrete_team(ctx, *m, "team2")),
                (Some(x), Some(y)) if teams.contains(&x) && teams.contains(&y)
            )
        })
        .collect();
    let mut added: Vec<usize> = Vec::new();
    let mut covered: Vec<usize> = po
        .iter()
        .flat_map(|m| {
            [concrete_team(ctx, *m, "team1"), concrete_team(ctx, *m, "team2")]
                .into_iter()
                .flatten()
        })
        .collect();
    // 第一遍：优先覆盖还没进过季后赛的队伍；第二遍：纯补长度。
    for &mid in &candidates {
        if po.len() + added.len() >= target {
            break;
        }
        let (Some(x), Some(y)) = (
            concrete_team(ctx, mid, "team1"),
            concrete_team(ctx, mid, "team2"),
        ) else {
            continue;
        };
        if !covered.contains(&x) || !covered.contains(&y) {
            added.push(mid);
            if !covered.contains(&x) {
                covered.push(x);
            }
            if !covered.contains(&y) {
                covered.push(y);
            }
        }
    }
    for &mid in &candidates {
        if po.len() + added.len() >= target {
            break;
        }
        if !added.contains(&mid) {
            added.push(mid);
        }
    }
    if added.is_empty() {
        return;
    }
    po.extend(added.iter().copied());
    set_comp_playoffs(ctx, c.b, &po);
}

/// 把某容器的 standings key 集合整体换成 teams（全部 0-0）。
/// 注意：这是**换 key 集合**，和每轮清零（保留原 key）不同 —— 引擎的 team→competition
/// 索引如果和 standings key 不一致就可能卡死。所以调用前必须同步改 Team.league_id，
/// 两边一起改才不会脱节。
fn rewrite_standings_keys(ctx: &mut StableServerCtx<'_>, cid: usize, teams: &[usize]) -> bool {
    let mut ids = teams.to_vec();
    ids.sort_unstable();
    ids.dedup();
    if ids.is_empty() {
        return false;
    }
    let body = ids
        .iter()
        .map(|t| {
            format!(
                "\"{}\":{{\"assist\":0,\"death\":0,\"kill\":0,\"lose\":0,\"set_lose\":0,\"set_win\":0,\"win\":0}}",
                t
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    rec_set_json(ctx,
        RecordKindV1::LeagueCompetition,
        cid,
        "standings",
        &format!("{{{}}}", body),
    )
}

/// 路 B：把新组的 6 队真正搬进承办容器。
///   - `Team.league_id` 改成承办容器的 League id
///   - 容器 standings 换成**只有新组 6 真队**（挂名队不再进积分表）
/// 返回 (搬了几队, standings 写入是否成功, 该容器 League id)。
fn move_group_to_container(
    ctx: &mut StableServerCtx<'_>,
    cid: usize,
    league_name: &str,
    teams: &[usize; 6],
) -> (usize, bool, Option<usize>) {
    let lid = league_id_by_name(ctx, league_name);
    let mut moved = 0usize;
    if let Some(lid) = lid {
        for &t in teams {
            if rec_set_json(ctx, RecordKindV1::Team, t, "league_id", &lid.to_string()) {
                moved += 1;
            }
        }
    }
    let ok = if STRIP_FILLERS {
        rewrite_standings_keys(ctx, cid, teams)
    } else {
        let mut rows = teams.to_vec();
        rows.extend(filler_teams_in(ctx, cid));
        rewrite_standings_keys(ctx, cid, &rows)
    };
    (moved, ok, lid)
}

// ============================ 第二轮卡位赛（真打 BO7） ============================

/// 从 Match.running_state 读比赛结果：`{"End":{"winner":12,"team1_score":4,...}}`。
fn match_result(ctx: &StableServerCtx<'_>, mid: usize) -> Option<(usize, i64, i64)> {
    let j = match_running(ctx, mid)?;
    if !j.contains("\"End\"") {
        return None;
    }
    let winner = field_i64(&j, "winner")?;
    if winner < 0 {
        return None;
    }
    Some((
        winner as usize,
        field_i64(&j, "team1_score").unwrap_or(0),
        field_i64(&j, "team2_score").unwrap_or(0),
    ))
}

/// 找 n 个未被任何 competition 引用、日期还在 2099 的等待中 Match。
fn find_orphan_matches(ctx: &StableServerCtx<'_>, n: usize) -> Vec<usize> {
    let mut used: HashSet<usize> = HashSet::new();
    for cid in ctx.record_ids(RecordKindV1::LeagueCompetition) {
        if let Some(j) = ctx.record_get_json(RecordKindV1::LeagueCompetition, cid, "matches") {
            used.extend(parse_ids(&j));
        }
        if let Some(j) = ctx.record_get_json(RecordKindV1::LeagueCompetition, cid, "playoffs") {
            used.extend(parse_ids(&j));
        }
    }
    for cid in ctx.record_ids(RecordKindV1::TournamentCompetition) {
        if let Some(j) = ctx.record_get_json(RecordKindV1::TournamentCompetition, cid, "matches") {
            used.extend(parse_ids(&j));
        }
    }
    let mut out = Vec::new();
    for mid in ctx.record_ids(RecordKindV1::Match) {
        if out.len() >= n {
            break;
        }
        if used.contains(&mid) || is_played(ctx, mid) {
            continue;
        }
        let d = match_date(ctx, mid);
        if d.starts_with("2099") {
            out.push(mid);
        }
    }
    out
}

fn append_matches_to_comp(ctx: &mut StableServerCtx<'_>, cid: usize, extra: &[usize]) -> bool {
    let Some(mj) = ctx.record_get_json(RecordKindV1::LeagueCompetition, cid, "matches") else {
        return false;
    };
    let mut ids = parse_ids(&mj);
    for &m in extra {
        if !ids.contains(&m) {
            ids.push(m);
        }
    }
    let json = format!(
        "[{}]",
        ids.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(",")
    );
    rec_set_json(ctx, RecordKindV1::LeagueCompetition, cid, "matches", &json)
}

/// 把追加的卡位赛 Match 从 competition.matches 里摘掉，并送回 2099 孤儿区。
fn remove_card_matches(ctx: &mut StableServerCtx<'_>, cid: usize, extra: &[usize]) {
    if let Some(mj) = ctx.record_get_json(RecordKindV1::LeagueCompetition, cid, "matches") {
        let ids: Vec<usize> = parse_ids(&mj)
            .into_iter()
            .filter(|m| !extra.contains(m))
            .take(45)
            .collect();
        let json = format!(
            "[{}]",
            ids.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(",")
        );
        rec_set_json(ctx, RecordKindV1::LeagueCompetition, cid, "matches", &json);
    }
    for &m in extra {
        rec_set_string(ctx,
            RecordKindV1::Match,
            m,
            "date",
            "2099-12-31T00:00:00",
        );
    }
}

/// 把已打完的槽位标成练习赛（尝试让赛程页不再列旧组对阵）。
fn mark_practice_slots(ctx: &mut StableServerCtx<'_>, mids: &[Vec<usize>], end: usize) -> usize {
    let mut n = 0usize;
    if !HIDE_PLAYED_PHASES {
        return 0;
    }
    for v in mids {
        for &mid in v.iter().take(end.min(45)) {
            if is_played(ctx, mid)
                && rec_set_json(ctx, RecordKindV1::Match, mid, "is_practice", "true")
            {
                n += 1;
            }
        }
    }
    n
}

/// 某队在一组槽位里的最新比赛日期（取字符串最大，ISO 日期可直接比）。
fn latest_played_day(ctx: &StableServerCtx<'_>, mids: &[Vec<usize>], end: usize) -> Option<String> {
    let mut best: Option<String> = None;
    for v in mids {
        for &mid in v.iter().take(end.min(45)) {
            if !is_played(ctx, mid) {
                continue;
            }
            let d = match_date(ctx, mid);
            if d.is_empty() {
                continue;
            }
            if best.as_ref().map_or(true, |b| d > *b) {
                best = Some(d);
            }
        }
    }
    best.map(|d| d.split('T').next().unwrap_or(&d).to_string())
}

fn match_day(ctx: &StableServerCtx<'_>, mid: usize) -> Option<String> {
    // 语义必须和旧版完全一致：date 字段**存在**就返回 Some（哪怕是个空串），
    // 只有读不到字段才返回 None。`maybe_cards` 靠这个区分「没日期」和「空日期」。
    // 所以这里不能用 `match_date`（它把 None 变成 ""），单独读一次。
    ctx.record_get_string(RecordKindV1::Match, mid, "date")
        .map(|d| d.split('T').next().unwrap_or(&d).to_string())
}

/// 按名次写第三轮分组（可重复调用；只在槽位未开打时调用）。
fn apply_card_groups(
    ctx: &mut StableServerCtx<'_>,
    cids: &[usize; 3],
    mids: &[Vec<usize>],
    groups: &[[usize; 6]; 3],
    season_tag: usize,
) -> bool {
    let labels = ["S", "A", "B"];
    let league_names = ["TACC", "TACC2", "TACJ"];
    let mut all_ok = true;
    for i in 0..3 {
        let (ok, total) = write_segment(ctx, &mids[i], 2 * RR_PER_ROUND, &groups[i]);
        let (_moved, st_ok, _lid) =
            move_group_to_container(ctx, cids[i], league_names[i], &groups[i]);
        ctx.save_set_string(
            &format!("rr_group_{}_{}_2", season_tag, labels[i]),
            &groups[i]
                .iter()
                .map(|t| t.to_string())
                .collect::<Vec<_>>()
                .join(","),
        );
        if ok != total || !st_ok {
            all_ok = false;
        }
    }
    ctx.save_set_string(&format!("move_done_{}_2", season_tag), "1");
    all_ok
}

/// 卡位赛结果 → 第三轮分组。
///   S5 vs A2、S6 vs A1：胜者留 S，败者去 A
///   A5 vs B2、A6 vs B1：胜者升 A，败者去 B
fn groups_from_cards(
    s: &[usize],
    a: &[usize],
    b: &[usize],
    pairs: &[(usize, usize)],
    winners: &[usize],
) -> Option<[[usize; 6]; 3]> {
    if s.len() < 6 || a.len() < 6 || b.len() < 6 || pairs.len() != 4 || winners.len() != 4 {
        return None;
    }
    let mut losers = Vec::with_capacity(4);
    for (i, &(x, y)) in pairs.iter().enumerate() {
        losers.push(if winners[i] == x { y } else { x });
    }
    Some([
        [s[0], s[1], s[2], s[3], winners[0], winners[1]],
        [a[2], a[3], losers[0], losers[1], winners[2], winners[3]],
        [b[2], b[3], b[4], b[5], losers[2], losers[3]],
    ])
}

fn notify_cards_scheduled(
    ctx: &mut StableServerCtx<'_>,
    pairs: &[(usize, usize)],
    dates: &[String],
) {
    let mut content = String::from("KPL 第二轮卡位赛（BO7）对阵：\n");
    for (i, &(x, y)) in pairs.iter().enumerate() {
        let d = dates.get(i).cloned().unwrap_or_default();
        let up = if i < 2 { "S/A" } else { "A/B" };
        content.push_str(&format!(
            "{} {} vs {}（{} 卡位）\n",
            d,
            team_name(ctx, x),
            team_name(ctx, y),
            up
        ));
    }
    content.push_str("胜者进入上一组，败者落入下一组。");
    for tid in all_real_kpl_team_ids(ctx) {
        ctx.news_push(tid, "KPL 第二轮卡位赛对阵", &content, "KPL");
    }
}

fn notify_card_results(
    ctx: &mut StableServerCtx<'_>,
    pairs: &[(usize, usize)],
    results: &[(usize, i64, i64)],
    groups: Option<&[[usize; 6]; 3]>,
) {
    if results.is_empty() {
        let content =
            String::from("KPL 第二轮卡位赛未能在第三轮开打前完成，第三轮按第二轮名次分组。\n");
        for tid in all_real_kpl_team_ids(ctx) {
            ctx.news_push(tid, "KPL 卡位赛结果", &content, "KPL");
        }
        return;
    }
    let mut content = String::from("KPL 第二轮卡位赛（BO7）结果：\n");
    for (i, &(x, y)) in pairs.iter().enumerate() {
        let Some(&(winner, s1, s2)) = results.get(i) else {
            continue;
        };
        let (w, l) = if winner == x { (x, y) } else { (y, x) };
        content.push_str(&format!(
            "{} {} - {} {}\n",
            team_name(ctx, x),
            s1,
            s2,
            team_name(ctx, y)
        ));
        content.push_str(&format!(
            "  {} 胜，{} 负\n",
            team_name(ctx, w),
            team_name(ctx, l)
        ));
    }
    if let Some(g) = groups {
        content.push_str("第三轮分组：\n");
        for (label, t) in ["S", "A", "B"].iter().zip(g.iter()) {
            let names: Vec<String> = t.iter().map(|&x| team_name(ctx, x)).collect();
            content.push_str(&format!("{}组：{}\n", label, names.join("、")));
        }
    }
    for tid in all_real_kpl_team_ids(ctx) {
        ctx.news_push(tid, "KPL 卡位赛结果", &content, "KPL");
    }
}

/// 全部真 KPL 队（roster 里的 18 队）——新闻收件人用这个。
/// 旧写法只扫「未 finalize」容器的积分表：16 场季后赛打完后 A/B 被强制
/// finalize，就只剩 S 组，新闻只推给一个联赛（玩家实测反馈「只退给一个联赛里」）。
fn all_real_kpl_team_ids(ctx: &StableServerCtx<'_>) -> Vec<usize> {
    if let Some(v) = lock_tick().real_teams.clone() {
        return v;
    }
    let mut ids: Vec<usize> = ctx
        .record_ids(RecordKindV1::Team)
        .into_iter()
        .filter(|&t| is_real_kpl(&team_name(ctx, t)))
        .collect();
    ids.sort_unstable();
    ids.dedup();
    lock_tick().real_teams = Some(ids.clone());
    ids
}

/// 第二轮卡位赛主流程：30 场边界布置 → 4 场 BO7 → 读结果 → 重写第三轮分组。
fn maybe_cards(ctx: &mut StableServerCtx<'_>) {
    if !CARD_MATCHES || !REG_GROUP_EXPERIMENT {
        return;
    }
    let Some(c) = sab_comps(ctx) else { return };
    let cids = [c.s, c.a, c.b];
    let mut mids: Vec<Vec<usize>> = Vec::new();
    let mut played: Vec<usize> = Vec::new();
    for &cid in &cids {
        let Some(v) = comp_mids(ctx, cid) else { return };
        if v.len() < 45 {
            return;
        }
        played.push(v[..45].iter().filter(|m| is_played(ctx, **m)).count());
        mids.push(v);
    }
    let season_tag = mids[0][0];
    let done_key = format!("card_done_{}", season_tag);
    if ctx.save_get_string(&done_key).is_some() {
        return;
    }
    let setup_key = format!("card_setup_{}", season_tag);
    let round3_started = mids
        .iter()
        .any(|v| v[30..45].iter().any(|m| is_played(ctx, *m)));

    if ctx.save_get_string(&setup_key).is_none() {
        // 安全：没有布置记录却有多余 Match 引用（上次写到一半崩溃）→ 先摘掉
        for &cid in &cids {
            if let Some(v) = comp_mids(ctx, cid) {
                if v.len() > 45 {
                    let extra: Vec<usize> = v[45..].to_vec();
                    remove_card_matches(ctx, cid, &extra);
                }
            }
        }
        // 还没到 30 场，或第三轮已经开打（来不及插卡位赛）→ 不动
        if played.iter().any(|&p| p < 2 * RR_PER_ROUND) || round3_started {
            return;
        }
        // 老档可能已经写了第三轮分组；新档由这里写。只要有任一槽位已打就不动。
        let Some(s_rank) = saved_rank(ctx, cids[0], 2) else {
            return;
        };
        let Some(a_rank) = saved_rank(ctx, cids[1], 2) else {
            return;
        };
        let Some(b_rank) = saved_rank(ctx, cids[2], 2) else {
            return;
        };
        let Some((prov_s, prov_a, prov_b)) = new_groups(2, &s_rank, &a_rank, &b_rank) else {
            return;
        };
        let provisional = [prov_s, prov_a, prov_b];
        // ① 先把临时第三轮分组落盘（保证 3/17 第三轮能开打）
        apply_card_groups(ctx, &cids, &mids, &provisional, season_tag);
        // ② 旧的两轮标练习赛（赛程页尽量不再显示旧组对阵）
        mark_practice_slots(ctx, &mids, 2 * RR_PER_ROUND);
        // ③ 借 4 场孤儿 Match 改成 BO7
        let pairs = [
            (s_rank[4], a_rank[1]), // S5 vs A2
            (s_rank[5], a_rank[0]), // S6 vs A1
            (a_rank[4], b_rank[1]), // A5 vs B2
            (a_rank[5], b_rank[0]), // A6 vs B1
        ];
        let card_mids = find_orphan_matches(ctx, 4);
        if card_mids.len() != 4 {
            ctx.save_set_string(&done_key, "1");
            return;
        }
        // 日期：第三轮首场前 4 天开始，但不能早于当前最新已打日期 +1。
        // 三组取最早的那个第三轮首场日，保证三个容器开打前 4 场都结束。
        let r3_day = mids
            .iter()
            .filter_map(|v| {
                match_day(ctx, v[30]).and_then(|d| {
                    d.split('T').next().map(|s| s.to_string())
                })
            })
            .min();
        let r3_first = r3_day.as_ref().map(|d| shift_day(d, -4));
        let last_played = latest_played_day(ctx, &mids, 45);
        let start_day = match (r3_first, last_played) {
            (Some(r3), Some(lp)) => {
                let lp_next = shift_day(&lp, 1);
                if lp_next > r3 {
                    lp_next
                } else {
                    r3
                }
            }
            (Some(r3), None) => r3,
            (None, Some(lp)) => shift_day(&lp, 1),
            (None, None) => String::from("2026-03-12"),
        };
        let mut dates: Vec<String> = Vec::new();
        for k in 0..4 {
            dates.push(shift_day(&start_day, k as i64));
        }
        // 安全阀：4 场必须全部排在第三轮首场之前，否则又会出现「打 1 场第三轮
        // 就开打、卡位赛被放弃」的情况。没有空档就跳过卡位赛（保留临时分组）。
        let no_room = r3_day
            .as_ref()
            .map(|r3| dates.last().map_or(true, |d| d.as_str() >= r3.as_str()))
            .unwrap_or(false);
        if no_room {
            ctx.save_set_string(&done_key, "1");
            return;
        }
        for (i, &mid) in card_mids.iter().enumerate() {
            let (x, y) = pairs[i];
            set_match_teams(ctx, mid, x, y);
            rec_set_json(ctx, RecordKindV1::Match, mid, "is_practice", "false");
            rec_set_json(ctx, RecordKindV1::Match, mid, "game_rule", "\"Game5V5\"");
            rec_set_json(ctx, RecordKindV1::Match, mid, "need_win", &CARD_NEED_WIN.to_string());
            rec_set_string(ctx,
                RecordKindV1::Match,
                mid,
                "date",
                &format!("{}T19:00:00", dates[i]),
            );
        }
        append_matches_to_comp(ctx, cids[0], &card_mids);
        ctx.save_set_string(
            &format!("card_mids_{}", season_tag),
            &card_mids
                .iter()
                .map(|m| m.to_string())
                .collect::<Vec<_>>()
                .join(","),
        );
        ctx.save_set_string(
            &format!("card_pairs_{}", season_tag),
            &pairs
                .iter()
                .map(|(x, y)| format!("{},{}", x, y))
                .collect::<Vec<_>>()
                .join(";"),
        );
        ctx.save_set_string(&setup_key, "1");
        notify_cards_scheduled(ctx, &pairs, &dates);
        return;
    }

    // ---- 已布置，检查结果 ----
    let card_mids: Vec<usize> = ctx
        .save_get_string(&format!("card_mids_{}", season_tag))
        .unwrap_or_default()
        .split(',')
        .filter_map(|x| x.trim().parse().ok())
        .collect();
    let pair_ids: Vec<usize> = ctx
        .save_get_string(&format!("card_pairs_{}", season_tag))
        .unwrap_or_default()
        .split(';')
        .flat_map(|p| p.split(',').filter_map(|x| x.trim().parse::<usize>().ok()))
        .collect();
    if card_mids.len() != 4 || pair_ids.len() != 8 {
        ctx.save_set_string(&done_key, "1");
        return;
    }
    let pairs: Vec<(usize, usize)> = pair_ids.chunks(2).map(|c| (c[0], c[1])).collect();
    let results: Vec<Option<(usize, i64, i64)>> =
        card_mids.iter().map(|&m| match_result(ctx, m)).collect();
    let all_end = results.iter().all(Option::is_some);

    if all_end {
        let res: Vec<(usize, i64, i64)> = results.into_iter().flatten().collect();
        let winners: Vec<usize> = res.iter().map(|r| r.0).collect();
        let Some(s_rank) = saved_rank(ctx, cids[0], 2) else {
            return;
        };
        let Some(a_rank) = saved_rank(ctx, cids[1], 2) else {
            return;
        };
        let Some(b_rank) = saved_rank(ctx, cids[2], 2) else {
            return;
        };
        let final_groups = groups_from_cards(&s_rank, &a_rank, &b_rank, &pairs, &winners);
        let can_rewrite = !round3_started
            && mids
                .iter()
                .all(|v| v[30..45].iter().all(|m| !is_played(ctx, *m)));
        if can_rewrite {
            if let Some(g) = &final_groups {
                apply_card_groups(ctx, &cids, &mids, g, season_tag);
            }
        }
        notify_card_results(ctx, &pairs, &res, if can_rewrite { final_groups.as_ref() } else { None });
        remove_card_matches(ctx, cids[0], &card_mids);
        ctx.save_set_string(&done_key, "1");
        ctx.save_set_string(&format!("regroup_done_{}_2", season_tag), "1");
        return;
    }

    if round3_started {
        // 4 场没打完第三轮就开了：放弃卡位赛，保留临时分组
        remove_card_matches(ctx, cids[0], &card_mids);
        notify_card_results(ctx, &pairs, &[], None);
        ctx.save_set_string(&done_key, "1");
        ctx.save_set_string(&format!("regroup_done_{}_2", season_tag), "1");
    }
}

/// 边界检查 + 执行重分组。只有三组都跨过边界才动作；每轮只做一次
/// （key 用「S 容器首场 id + 轮号」，每赛季唯一）。
fn maybe_regroup(ctx: &mut StableServerCtx<'_>) {
    if !REG_GROUP_EXPERIMENT {
        return;
    }
    let Some(c) = sab_comps(ctx) else { return };
    let cids = [c.s, c.a, c.b];
    let labels = ["S", "A", "B"];
    let mut mids: Vec<Vec<usize>> = Vec::new();
    let mut played: Vec<usize> = Vec::new();
    for &cid in &cids {
        let Some(v) = comp_mids(ctx, cid) else { return };
        if v.len() < 45 {
            return;
        }
        played.push(rr_played(ctx, &v[..45]));
        mids.push(v);
    }
    let season_tag = mids[0][0];

    for (round, boundary) in [(1usize, RR_PER_ROUND), (2usize, 2 * RR_PER_ROUND)] {
        // 第二轮的第三轮分组由卡位赛流程（maybe_cards）负责：先写临时分组，
        // 4 场 BO7 打完后再改成最终分组。这里不要直接按名次定死。
        if round == 2 && CARD_MATCHES {
            continue;
        }
        let done_key = format!("regroup_done_{}_{}", season_tag, round);
        if ctx.save_get_string(&done_key).is_some() {
            continue;
        }
        if played.iter().any(|&p| p < boundary) {
            continue;
        }
        // 名次快照必须三组都在（每组的 15 场边界触发 maybe_reset_rounds 时写入）
        let Some(s_rank) = saved_rank(ctx, cids[0], round) else {
            continue;
        };
        let Some(a_rank) = saved_rank(ctx, cids[1], round) else {
            continue;
        };
        let Some(b_rank) = saved_rank(ctx, cids[2], round) else {
            continue;
        };
        let Some((ns, na, nb)) = new_groups(round, &s_rank, &a_rank, &b_rank) else {
            continue;
        };
        let start = boundary;
        let blocked = mids
            .iter()
            .any(|m| m[start..start + 15].iter().any(|x| is_played(ctx, *x)));
        if blocked {
            continue;
        }
        let groups = [&ns, &na, &nb];
        let league_names = ["TACC", "TACC2", "TACJ"];
        for i in 0..3 {
            write_segment(ctx, &mids[i], start, groups[i]);
            // 路 B（实验）：把队伍真正搬进新联赛，并换掉 standings 的 key 集合，
            // 让 UI 的积分表/队伍归属跟实际分组一致。
            if MOVE_TEAMS_EXPERIMENT {
                move_group_to_container(ctx, cids[i], league_names[i], groups[i]);
            }
            // 记录本容器这一轮的 6 队（下一轮名次用）
            ctx.save_set_string(
                &format!("rr_group_{}_{}_{}", season_tag, labels[i], round),
                &groups[i].iter().map(|t| t.to_string()).collect::<Vec<_>>().join(","),
            );
        }
        // 第一轮打完：把 0-14 槽位标成练习赛，尽量让赛程页不再列旧组对阵
        if round == 1 {
            mark_practice_slots(ctx, &mids, RR_PER_ROUND);
            // 第一轮结束 → 显示名从「一组/二组/三组」切回「S组/A组/B组」。
            set_sab_display(ctx);
        }
        // 每轮新分组 push 成新闻（跟赛季初抽签一样，所有 CN 队伍都收到）
        notify_regroup(ctx, round, &groups);
        if MOVE_TEAMS_EXPERIMENT {
            ctx.save_set_string(&format!("move_done_{}_{}", season_tag, round), "1");
        }
        ctx.save_set_string(&done_key, "1");
    }
}

/// 路 B 的补搬：老档里重分组已经只改了 Match（路 A），没有搬队。
/// 读每轮存下来的 `rr_group_*`，如果该轮下一段还没开打，就把队伍补搬过去
/// （league_id + standings key 集合）。新档在 `maybe_regroup` 里已经搬过、
/// 会写 `move_done_*` 标记，这里直接跳过。
fn maybe_repair_moves(ctx: &mut StableServerCtx<'_>) {
    if !MOVE_TEAMS_EXPERIMENT {
        return;
    }
    let Some(c) = sab_comps(ctx) else { return };
    let cids = [c.s, c.a, c.b];
    let labels = ["S", "A", "B"];
    let league_names = ["TACC", "TACC2", "TACJ"];
    let Some(mids0) = comp_mids(ctx, cids[0]) else { return };
    let Some(&season_tag) = mids0.first() else { return };
    for round in 1usize..=2 {
        let done_key = format!("move_done_{}_{}", season_tag, round);
        if ctx.save_get_string(&done_key).is_some() {
            continue;
        }
        // 该轮对应的下一段（round*15 .. round*15+15）必须一场未打，否则补搬会
        // 把已打出来的积分表一起重置，损失战绩。
        let start = round * RR_PER_ROUND;
        let mut safe = true;
        for &cid in &cids {
            let Some(v) = comp_mids(ctx, cid) else {
                safe = false;
                break;
            };
            if v.len() < start + 15 || v[start..start + 15].iter().any(|m| is_played(ctx, *m)) {
                safe = false;
                break;
            }
        }
        if !safe {
            continue;
        }
        let mut parsed: Vec<[usize; 6]> = Vec::new();
        for label in labels {
            let key = format!("rr_group_{}_{}_{}", season_tag, label, round);
            let Some(s) = ctx.save_get_string(&key) else {
                parsed.clear();
                break;
            };
            let ids: Vec<usize> = s
                .split(',')
                .filter_map(|x| x.trim().parse().ok())
                .collect();
            if ids.len() != 6 {
                parsed.clear();
                break;
            }
            parsed.push([ids[0], ids[1], ids[2], ids[3], ids[4], ids[5]]);
        }
        if parsed.len() != 3 {
            continue;
        }
        for i in 0..3 {
            move_group_to_container(ctx, cids[i], league_names[i], &parsed[i]);
        }
        let refs = [&parsed[0], &parsed[1], &parsed[2]];
        notify_regroup(ctx, round, &refs);
        ctx.save_set_string(&done_key, "1");
    }
}

/// 重分组结果 push 成新闻（每轮一次）。标题写清是**下一轮**的分组，
/// 这样旧新闻不会被误当成当前分组。推给所有 CN 真队。
fn notify_regroup(
    ctx: &mut StableServerCtx<'_>,
    round: usize,
    groups: &[&[usize; 6]; 3],
) {
    let next = round + 1;
    let stage = match next {
        2 => "第二",
        3 => "第三",
        _ => "下一",
    };
    let title = format!("KPL 第{}轮分组", stage);
    let mut content = format!("KPL 第{}轮结束，第{}轮分组如下：\n", round, stage);
    for (label, g) in ["S", "A", "B"].iter().zip(groups.iter()) {
        let names: Vec<String> = g.iter().map(|&t| team_name(ctx, t)).collect();
        content.push_str(&format!("{}组：{}\n", label, names.join("、")));
    }
    for tid in all_real_kpl_team_ids(ctx) {
        ctx.news_push(tid, &title, &content, "KPL");
    }
}

/// 每赛季轮换时：记上赛季名次 + dump 当前分组（按 league_type 每季一次）。
fn maybe_sab_seed(ctx: &mut StableServerCtx<'_>) {
    let Some(c) = sab_comps(ctx) else { return };
    let ty = [c.s, c.a, c.b]
        .iter()
        .find_map(|&cid| ctx.record_get_string(RecordKindV1::LeagueCompetition, cid, "league_type"))
        .unwrap_or_else(|| String::from("?"));
    if ctx.save_get_string("sab_seed_type").as_deref() == Some(ty.as_str()) {
        return;
    }
    // 第一轮分组的新闻改由 maybe_draw_groups 用「一组/二组/三组」推送。
    ctx.save_set_string("sab_seed_type", &ty);
}

struct KplNaming;

impl StableServerExtension for KplNaming {
    fn on_server_start(&self, ctx: &mut StableServerCtx<'_>) {
        // 进服 / 读档：比赛记录可能整批重建（id 会被复用），两个缓存都必须作废。
        // 这一步放在 START_DONE 判断**之前** —— 同一个进程里换存档再进服时，
        // 下面的初始化会被跳过，但缓存里的 Match id 已经属于上一份存档了。
        played_cache_reset();
        cache_clear();
        // 同进程换存档时 `WORLD_ADDR` 还指着上一份存档的堆、`SEED_TRIES` 还带着
        // 上一份的退避进度 —— 种子表定位状态必须跟着存档一起作废。
        seed_locate_reset();
        if START_DONE.swap(true, Ordering::SeqCst) {
            return;
        }
        rename_china(ctx);
        fix_roles(ctx);
        rename_bench(ctx);
        rename_cn_all(ctx);
        set_bo(ctx);
        // 挂名队不许买人（开档时先清一次，之后每个 tick 复查）。
        block_filler_transfers(ctx);
        // S/A/B 同级（A 组不再是「二级联赛」），赶在任何升降级判定之前。
        enforce_same_tier(ctx);
        zero_ab_prizes(ctx);
        // 数据包自检：只装本 mod 时所有认队名的逻辑都会静默跳过，这里推一次
        // 新闻说明原因（排在任何「认队名」的步骤之前，越早越好）。
        check_data_pack(ctx);
        // 新档进档：本档还没开打就抽签（18 真队随机分一组/二组/三组）。
        maybe_draw_groups(ctx);
        // 显示层：读档时按当前轮次对齐「一组/二组/三组」或「S/A/B」。
        sync_display_names(ctx);
        make_single_rr(ctx);
        make_sab_r6(ctx);
        strip_fillers_all(ctx);
        maybe_normalize_dates(ctx);
        maybe_reset_rounds(ctx);
        maybe_regroup(ctx);
        maybe_cards(ctx);
        clear_po_board(ctx);
        maybe_playoffs(ctx);
        // 抽签之后把杯赛里的挂名队/重复队换成没进杯赛的真队（只改杯赛记录）。
        maybe_swap_cup_fillers(ctx);
        maybe_repair_moves(ctx);
        maybe_restore_fillers(ctx);
        // 诊断：把「这次到底选中了哪三个容器、每个容器打了几场」写进存档键
        // `kpl_diag_season`。只在进服/读档时写一次，不进每 tick 路径。
        diag_season(ctx);
        // 诊断：杯赛（大师赛/挑战者杯）记录全量 dump 到桌面文件。
        // 按字段名搜存档是无效方法（实测 0 次命中），只有走记录接口才读得到。
        // 这里先写一份（带签名），之后每 tick 由 maybe_dump_cups 在杯赛状态变化时重写。
        maybe_dump_cups(ctx);
    }

    /// 每个管理 tick 开始前重写一遍季后赛对阵：引擎若在季后赛轮次事件里重新播种
    /// （CN 容器原始引用是 CompetitionRank），这里会立刻改回来，保证当天开打的
    /// 一定是我们的对阵。
    fn before_management_tick(&self, ctx: &mut StableServerCtx<'_>) {
        // 每个 tick 重新开始，读取缓存从空开始。
        cache_clear();
        played_cache_age();
        // S/A/B 同级：每个 tick 都确认 A 组还是 div0（引擎若在赛季末 rebuild
        // 联赛时写回 div1，这里马上改回去，避免下一次升降级判定读到旧值）。
        enforce_same_tier(ctx);
        // 挂名队不许买人：转会预算清零，防止它们抢真 KPL 队的选手。
        block_filler_transfers(ctx);
        // 先把 45 场打完的 S/A/B 积分表补回 10 队，再改季后赛对阵。5/4 国际杯
        // 抽签紧跟在 tick 开始后，这一步是抽签前最后一次修正数据的机会。
        maybe_restore_fillers(ctx);
        maybe_playoffs(ctx);
        // A/B 组奖金表清零（只留 S 组一张表），放在抽签/发奖之前。
        zero_ab_prizes(ctx);
        // maybe_playoffs 每次都会把 B 的季后赛清空，补槽必须排在它后面。
        maybe_fill_b_playoffs(ctx);
        // B 组 finalized 之后 1-6 名取不到队，国际杯要抽 B 组的话种子池会凑不满。
        maybe_fix_cup_allocation(ctx);
        // 抽签在 tick 里完成；下一次 tick 开始时就能把挂名队换成真队。
        maybe_swap_cup_fillers(ctx);
    }

    fn after_management_tick(&self, ctx: &mut StableServerCtx<'_>) {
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
        if cup_may_have_moved {
            played_cache_reset();
        }
        cache_clear();
        for ev in events {
            nc = ev.seq;
            match &ev.kind {
                Some(ManagementEventKindV1::SeasonRollover) => {
                    rename_china(ctx);
                    fix_roles(ctx);
                    rename_bench(ctx);
                    rename_cn_all(ctx);
                    maybe_sab_seed(ctx);
                    set_bo(ctx);
                    // 新赛季赞助/预算会重算，挂名队又要清一次。
                    block_filler_transfers(ctx);
                    // 新赛季联赛记录重建后立刻恢复 S/A/B 同级。
                    enforce_same_tier(ctx);
                    zero_ab_prizes(ctx);
                    // 每档联赛刚建好（含 6/22 夏季赛 = 转会期开始）：抽签 + push。
                    // 先自检数据包——缺包时抽签必然跳过，让玩家知道是为什么。
                    check_data_pack(ctx);
                    maybe_draw_groups(ctx);
                    sync_display_names(ctx);
                    make_single_rr(ctx);
                    make_sab_r6(ctx);
                    strip_fillers_all(ctx);
                    maybe_normalize_dates(ctx);
                    maybe_reset_rounds(ctx);
                    maybe_regroup(ctx);
                    maybe_cards(ctx);
                    clear_po_board(ctx);
                    maybe_playoffs(ctx);
                    maybe_repair_moves(ctx);
                }
                Some(ManagementEventKindV1::MatchFinished) => {
                    maybe_reset_rounds(ctx);
                    maybe_regroup(ctx);
                    maybe_cards(ctx);
                    maybe_playoffs(ctx);
                    maybe_restore_fillers(ctx);
                }
                // 转会完成后可能有新选手进入 CN 赛区，补一次中文名/查重。
                // 全量扫描很贵，而转会期里这个事件是成批来的：只记一笔，
                // 等整批事件处理完再扫一次（见下面 need_rename）。
                Some(ManagementEventKindV1::TransferCompleted) => need_rename = true,
                _ => {}
            }
        }
        if need_rename {
            rename_cn_all(ctx);
        }
        // 诊断：杯赛（大师赛/挑战者杯）状态变化时重写桌面文件。
        // 只挂在这一批里真有 MatchFinished / SeasonRollover 的时候 —— 杯赛
        // 记录不在 tick 缓存里，每 tick 扫描会平白多出几十次 FFI；
        // 而杯赛状态只可能随这两类事件变化。
        if cup_may_have_moved {
            maybe_dump_cups(ctx);
        }
        CURSOR.store(nc, Ordering::SeqCst);
    }
}

// ======================= 客户端：完整 16 场季后赛面板 =======================
//
// 原生联赛页的 `#league_playoff` 只有 8 个卡位（引擎每个 LeagueCompetition
// 固定 8 个季后赛槽），而本 mod 的 16 场分在 S/A 两个容器里，所以原生页和
// 日历最多只显示一半。这里在底部栏加一个「季后赛」按钮，展开一个照原版对
// 阵卡样式（327×107 深色圆角卡、40px 队徽槽、队名 + 比分、分隔线）排版
// 的完整 16 场面板，数据全部来自服务端落盘的 `kpl_po_board`。
//
// 纯客户端只读：不写存档、不改比赛记录，因此不影响判定。

use mod_api_stable::{ClientSceneKindV1, SceneKindV1, StableClient, StableExtension, UiEventKindV1};
use std::sync::Arc;

const PO_BTN_PATH: &str = "main.bottom.po_btn";
const PO_UI_PATH: &str = "main.po_ui";

/// 底部栏按钮。位置必须避开原版两组控件：
///   左侧：撤销/重做 0-96、「全部标为已读」111-487
///   中间：时钟 680-960（anchor 0.5，中心 820）
///   右侧：关闭转会期 / 跳过休整 / 结束教程 都是右锚定 1231-1404，Proceed 1429+
/// 原来放在 1111-1223，和右锚定的「关闭转会期」只差 8px，转会期看着挤在一起。
/// 改放到「全部标为已读」与时钟之间的空档（500-640），两边各留 13 / 20px。
const PO_BTN_SRC: &str = r#"
po_btn:color_icon_button {
  @"asset/base/style/main#secondary_button";
  x: 500px;
  y: 0px;
  width: 140px;
  height: 40px;
  text: {
    text: "季后赛";
    font: "asset/base/font/set/bold";
    size: 16;
    align_x: Center;
    align_y: Center;
  }
}
"#;

const PO_ROOT_SRC: &str = r#"
po_ui:empty {
  width: 100%;
  height: 100%;
  z: 2000;
  visible: false;
}
"#;

/// 面板外壳：和原生 `rank` 页同尺寸（1600×968 居中），背板用原版
/// `#161721` + 12 圆角。
const PO_SHELL_SRC: &str = r#"
panel:color {
  x: 32px;
  y: 24px;
  width: 1600px;
  height: 968px;
  color: #161721ff;
  rounding: Uniform { rounding: 12; }
}
"#;

const PO_ROWS: usize = 16;

/// 一场一张卡，照原版 `#league_playoff` 的对阵卡排版：
///   327×107 深色卡（#1d1f2c，12 圆角），上下两行各 53px：
///   40×40 队徽槽 + 队名 + 右对齐比分，中间 1px 分隔线。
/// 卡片顶部各多一行小字（轮次 + 日期），所以整卡高 134px。
/// 布局照原版对阵页：4 列 × 4 行，列 = 轮次推进（R1 → R2 → R3/R4 → 决赛周），
/// 行 = 当轮第几场。
fn po_row_src(slot: usize) -> String {
    let col = slot / 4;
    let row = slot % 4;
    // 面板 1600×968：4 列 × 392（卡 327 + 65 间距）+ 左右 16 边距 = 1572；
    // 纵向从 y=80 起，每行 205（标题 20 + 卡 107 + 78 间隙），第四行底 = 80+3*205+127 = 822。
    let x = 16 + 392 * col;
    let y = 80 + 205 * row;
    format!(
        r#"
#r{slot}:empty {{
  x: {x}px;
  y: {y}px;
  width: 327px;
  height: 196px;

  #card:color {{
    x: 0px;
    y: 24px;
    width: 327px;
    height: 107px;
    color: #1d1f2cff;
    rounding: Uniform {{ rounding: 12; }}
  }}

  #tag:label {{
    @"asset/base/style/main#label";
    x: 2px;
    y: 0px;
    width: 200px;
    height: 20px;
    size: 14;
    color: #8a93a6ff;
    align_x: Left;
    align_y: Center;
    text: "";
  }}

  #date:label {{
    @"asset/base/style/main#label";
    anchor_x: 1;
    pivot_x: 1;
    x: -2px;
    y: 0px;
    width: 96px;
    height: 20px;
    size: 14;
    color: #8a93a6ff;
    align_x: Right;
    align_y: Center;
    text: "";
  }}

  #team0:empty {{
    x: 0px;
    y: 24px;
    width: 327px;
    height: 53px;

    #logo_slot:color {{
      width: 40px;
      height: 40px;
      x: 10px;
      anchor_y: 0.5;
      pivot_y: 0.5;
      color: #161721ff;
      rounding: Uniform {{ rounding: 8; }}
      ignore_event: true;

      #logo:image {{
        width: 32px;
        height: 32px;
        anchor_x: 0.5;
        pivot_x: 0.5;
        anchor_y: 0.5;
        pivot_y: 0.5;
        ignore_event: true;
      }}
    }}

    #name:label {{
      @"asset/base/style/main#label";
      x: 56px;
      width: 210px;
      height: 53px;
      size: 18;
      color: #e8e8e8ff;
      align_x: Left;
      align_y: Center;
      text: "";
    }}

    #score:label {{
      @"asset/base/style/main#label";
      anchor_x: 1;
      pivot_x: 1;
      x: -10px;
      width: 40px;
      height: 53px;
      size: 18;
      color: #e8e8e8ff;
      align_x: Center;
      align_y: Center;
      text: "-";
    }}
  }}

  #divider:image {{
    source: "asset/base/sprite/white";
    width: 307px;
    height: 1px;
    x: 10px;
    y: 77px;
    color: #161721ff;
  }}

  #team1:empty {{
    x: 0px;
    y: 78px;
    width: 327px;
    height: 53px;

    #logo_slot:color {{
      width: 40px;
      height: 40px;
      x: 10px;
      anchor_y: 0.5;
      pivot_y: 0.5;
      color: #161721ff;
      rounding: Uniform {{ rounding: 8; }}
      ignore_event: true;

      #logo:image {{
        width: 32px;
        height: 32px;
        anchor_x: 0.5;
        pivot_x: 0.5;
        anchor_y: 0.5;
        pivot_y: 0.5;
        ignore_event: true;
      }}
    }}

    #name:label {{
      @"asset/base/style/main#label";
      x: 56px;
      width: 210px;
      height: 53px;
      size: 18;
      color: #e8e8e8ff;
      align_x: Left;
      align_y: Center;
      text: "";
    }}

    #score:label {{
      @"asset/base/style/main#label";
      anchor_x: 1;
      pivot_x: 1;
      x: -10px;
      width: 40px;
      height: 53px;
      size: 18;
      color: #e8e8e8ff;
      align_x: Center;
      align_y: Center;
      text: "-";
    }}
  }}
}}
"#
    )
}

fn po_header_src() -> String {
    let mut s = String::from(
        r#"
#header:empty {
  x: 0px;
  y: 0px;
  width: 1600px;
  height: 72px;
"#,
    );
    s.push_str(
        r#"
  #title:label {
    @"asset/base/style/main#bold_label";
    x: 32px;
    y: 14px;
    width: 520px;
    height: 32px;
    size: 23;
    color: #ffffffff;
    align_x: Left;
    align_y: Center;
    text: "KPL 季后赛 · 完整 16 场";
  }

  #sub:label {
    @"asset/base/style/main#label";
    x: 34px;
    y: 46px;
    width: 900px;
    height: 20px;
    size: 12;
    color: #8a93a6ff;
    align_x: Left;
    align_y: Center;
    text: "全部 BO7 · S/A 合流 · 自左向右四个比赛周：R1（4/16-4/17）→ R2（4/18-4/19）→ R3/R4（4/25-4/26）→ 决赛周（5/1-5/3）";
  }

  #state:label {
    @"asset/base/style/main#label";
    anchor_x: 1;
    pivot_x: 1;
    x: -80px;
    y: 14px;
    width: 520px;
    height: 40px;
    size: 14;
    color: #8a93a6ff;
    align_x: Right;
    align_y: Center;
    text: "";
  }

  #close:color_icon_button {
    @"asset/base/style/main#secondary_button";
    anchor_x: 1;
    pivot_x: 1;
    x: -24px;
    y: 14px;
    width: 40px;
    height: 40px;
    text: {
      text: "X";
      font: "asset/base/font/set/bold";
      size: 18;
      align_x: Center;
      align_y: Center;
    }
  }
"#,
    );
    s.push_str("}\n");
    s
}

struct PoState {
    in_game: bool,
    open: bool,
    frames: u64,
    rows: usize,
    dirty: bool,
    fail: u32,
    handlers: bool,
    /// 底部按钮这棵节点绑过 handler 了没有。节点被引擎重建（`ui_exists`
    /// 变 false）就要复位，否则那次重建后按钮是死的。
    btn_bound: bool,
    /// 诊断用：底部按钮被重建并重新绑定了几次、handler 真被触发了几次。
    /// 「按钮点不开」时看这两个数就能分清是「没绑上」还是「绑上了但被抵消」。
    btn_binds: u32,
    clicks: u32,
}

struct PoExt {
    st: Arc<Mutex<PoState>>,
}

impl StableExtension for PoExt {
    fn post_update(&self, ctx: &mut StableClient<'_>, _dt: u64) {
        po_tick(ctx, &self.st);
    }
}

fn po_tick(ctx: &mut StableClient<'_>, st: &Arc<Mutex<PoState>>) {
    let in_game = ctx.scene_kind() == Some(SceneKindV1::InGame);
    {
        let mut s = st.lock().unwrap();
        s.frames = s.frames.wrapping_add(1);
        if !in_game {
            if s.in_game {
                s.in_game = false;
                s.open = false;
                s.rows = 0;
                s.fail = 0;
                // 重进游戏界面时 UI 是全新的，绑定状态全部作废。
                s.handlers = false;
                s.btn_bound = false;
            }
            return;
        }
        s.in_game = true;
    }
    if !ctx.ui_exists("main") || !ctx.ui_exists("main.bottom") {
        return;
    }
    // 比赛流程界面（BP、对局、赛后）会盖住管理 UI，按钮跟着原版底部栏一起藏。
    let in_match = matches!(
        ctx.client_scene_kind(),
        Some(ClientSceneKindV1::Match)
            | Some(ClientSceneKindV1::MatchResult)
            | Some(ClientSceneKindV1::InGame)
            | Some(ClientSceneKindV1::SetFeedback)
            | Some(ClientSceneKindV1::LockerRoom)
    );
    if in_match {
        let was = {
            let mut s = st.lock().unwrap();
            let was = s.open;
            s.open = false;
            was
        };
        if was && ctx.ui_exists(PO_UI_PATH) {
            ctx.ui_set_visible(PO_UI_PATH, false);
        }
        if ctx.ui_exists(PO_BTN_PATH) {
            ctx.ui_set_visible(PO_BTN_PATH, false);
        }
        return;
    }
    if ctx.ui_visible(PO_BTN_PATH) == Some(false) {
        ctx.ui_set_visible(PO_BTN_PATH, true);
    }
    if ctx.key_pressed("F8") {
        let open = {
            let mut s = st.lock().unwrap();
            s.open = !s.open;
            s.dirty = true;
            s.open
        };
        if ctx.ui_exists(PO_UI_PATH) {
            ctx.ui_set_visible(PO_UI_PATH, open);
        }
    }
    let rows_before = po_ensure_ui(ctx, st);
    let dirty = {
        let mut s = st.lock().unwrap();
        // 面板开着时每秒重读一次赛程：比赛打完/对阵确定后比分和队名会自动更新。
        if s.open && s.frames % 60 == 0 {
            s.dirty = true;
        }
        // 刚建好一批卡片：内容还没填过，必须重绘一次。否则面板是空的，
        // 要等下一轮 60 帧（1 秒）才会画上。
        if s.open && rows_before != s.rows {
            s.dirty = true;
        }
        s.dirty && s.open
    };
    if dirty {
        po_redraw(ctx);
        st.lock().unwrap().dirty = false;
    }
}

/// 返回这一帧开始时的 `rows`（调用方用它判断「刚建了新的一批」，需要补一次绘制）。
fn po_ensure_ui(ctx: &mut StableClient<'_>, st: &Arc<Mutex<PoState>>) -> usize {
    let rows0 = st.lock().unwrap().rows;
    po_ensure_btn(ctx, st);
    if !ctx.ui_exists(PO_UI_PATH) {
        // ⚠️ 旧代码是 `fail >= 3` 就整局放弃建面板 —— 一次瞬时失败（比如那一帧
        // 原生 UI 还没就绪）会让人再也打不开面板，且 `fail` 只在离开游戏界面
        // 才归零。改成计数到 3 次后**降频重试**而不是放弃。
        let fails = st.lock().unwrap().fail;
        let retry = fails < 3 || st.lock().unwrap().frames % 120 == 0;
        if !retry {
            return rows0;
        }
        if !po_spawn_tree(ctx, "main", PO_ROOT_SRC) {
            st.lock().unwrap().fail = fails.saturating_add(1);
            return rows0;
        }
        st.lock().unwrap().fail = 0;
    }
    let shell = format!("{PO_UI_PATH}.panel");
    if !ctx.ui_exists(&shell) {
        if !po_spawn_tree(ctx, PO_UI_PATH, PO_SHELL_SRC) {
            return rows0;
        }
    }
    if !ctx.ui_exists(&format!("{shell}.header")) {
        if !po_spawn_tree(ctx, &shell, &po_header_src()) {
            return rows0;
        }
    }
    // ⚠️ 关闭按钮的绑定必须排在「建卡片」之前。
    //
    // 旧顺序是先建完 16 棵卡片子树才绑关闭按钮，而每帧只建 3 棵、任何一棵 spawn
    // 失败就直接 return。结果是一旦卡片建不出来（原生 UI 节点名对不上、某帧被
    // 抢走等），`handlers` 永远不置位 —— 面板显示出来但**点 × 关不掉**，因为
    // 那个按钮从来没绑过事件。用户实测踩到的就是这个（面板空白 + × 无反应）。
    // 关闭按钮在第一帧就已经存在（header 刚建好），所以这里立刻绑，不等卡片。
    let close_path = format!("{shell}.header.close");
    let close_exists = ctx.ui_exists(&close_path);
    // 节点不在 ⇒ `handlers` 作废（面板被引擎重建过，旧 handler 随节点没了）。
    if !close_exists {
        st.lock().unwrap().handlers = false;
    } else if !st.lock().unwrap().handlers {
        po_bind(ctx, st, &close_path, true);
        st.lock().unwrap().handlers = true;
    }
    // 16 张卡各自是一棵子树。每帧只建 3 棵（一整帧建 16 棵会让画面卡一下），
    // 用 `rows` 记录建到第几张。
    //
    // ⚠️ 这里有两个必须自愈的状态，否则面板会「显示出来但一片空白」：
    //   ① `rows` 只在离开游戏界面时才归零，一旦推进到 16 就再也不会重建；
    //      若中途某棵树其实没落地（spawn 失败被跳过、或引擎在重新加载 UI 时
    //      把节点丢了），`po_redraw` 之后对这些不存在的路径 `ui_set_text` 全部
    //      静默失败 —— 用户看到的就是空面板。
    //   ② 旧代码在任一棵建不出来时直接 `return`，`rows` 不再推进，于是
    //      「建完才绑」的关闭按钮永远绑不上 —— 这就是「点 × 关不掉」。
    // 处理：先探测第 0 棵是否真的存在，不存在就把 `rows` 拉回 0 重建；
    // 每帧只推进一批，且单棵失败不阻断后续。
    let mut rows = st.lock().unwrap().rows;
    if rows >= PO_ROWS && !ctx.ui_exists(&format!("{shell}.r0.team0.name")) {
        rows = 0; // 标记过「建完了」但节点其实不在：从头重建
        st.lock().unwrap().rows = 0;
    }
    if rows < PO_ROWS {
        let end = (rows + 3).min(PO_ROWS);
        for slot in rows..end {
            // 失败不回退 rows 以外的状态：这一棵下一轮还会被探测重建。
            let _ = po_spawn_tree(ctx, &shell, &po_row_src(slot));
        }
        st.lock().unwrap().rows = end;
    }
    let open = st.lock().unwrap().open;
    ctx.ui_set_visible(PO_UI_PATH, open);
    // 面板自检：把「节点到底建出来没有」写进存档，反馈者发存档即可定位。
    //
    // ⚠️ 必须**面板关着也写**。「按钮点不开」的现场就是 `open == 0`，旧代码
    // 只在打开时写诊断，等于永远抓不到点不开那一刻的状态。这里只在
    // `btnbinds` / `clicks` 变化时写，同一状态不重复写，不会把存档标脏。
    {
        let (binds, clicks) = {
            let s = st.lock().unwrap();
            (s.btn_binds, s.clicks)
        };
        let prev = ctx.save_get_string("kpl_diag_po_btn").unwrap_or_default();
        let now = format!("btnbinds={binds} clicks={clicks} open={}", open as u8);
        if prev != now {
            ctx.save_set_string("kpl_diag_po_btn", &now);
        }
    }
    if open {
        let shell2 = format!("{PO_UI_PATH}.panel");
        let (rows_n, binds, clicks, btn_ok) = {
            let s = st.lock().unwrap();
            (s.rows, s.btn_binds, s.clicks, s.btn_bound)
        };
        let diag = format!(
            "root={} shell={} header={} r0={} r0name={} close={} rows={} total={} cards={} \
             btn={} btnbinds={} clicks={}",
            ctx.ui_exists(PO_UI_PATH) as u8,
            ctx.ui_exists(&shell2) as u8,
            ctx.ui_exists(&format!("{shell2}.header")) as u8,
            ctx.ui_exists(&format!("{shell2}.r0")) as u8,
            ctx.ui_exists(&format!("{shell2}.r0.team0.name")) as u8,
            ctx.ui_exists(&format!("{shell2}.header.close")) as u8,
            rows_n,
            PO_ROWS,
            ctx.save_get_string(PO_BOARD_KEY)
                .map(|b| b.lines().skip(1).count())
                .unwrap_or(0),
            // btn = 底部按钮节点在不在；btnbinds = 重建重绑过几次；
            // clicks = handler 真被触发过几次（点了没开 = clicks 涨但 open 没开）。
            btn_ok as u8,
            binds,
            clicks,
        );
        if ctx.save_get_string("kpl_diag_po").as_deref() != Some(diag.as_str()) {
            ctx.save_set_string("kpl_diag_po", &diag);
        }
    }
    rows0
}

// -- 单节点 spawn（host 拒绝一次声明多个节点的 source） --

struct PoNode {
    name: String,
    src: String,
    kids: Vec<PoNode>,
}

fn po_spawn_tree(ctx: &mut StableClient<'_>, parent: &str, src: &str) -> bool {
    match po_parse_node(src) {
        Some(n) => po_spawn_node(ctx, parent, &n),
        None => false,
    }
}

fn po_spawn_node(ctx: &mut StableClient<'_>, parent: &str, node: &PoNode) -> bool {
    let path = format!("{parent}.{}", node.name);
    if !ctx.ui_exists(&path) && !ctx.ui_spawn_source(parent, &node.src) {
        return false;
    }
    node.kids.iter().all(|k| po_spawn_node(ctx, &path, k))
}

fn po_find_open(b: &[u8], mut i: usize) -> Option<usize> {
    let mut in_str = false;
    while i < b.len() {
        let c = b[i];
        if in_str {
            if c == b'\\' {
                i += 2;
                continue;
            }
            if c == b'"' {
                in_str = false;
            }
        } else if c == b'"' {
            in_str = true;
        } else if c == b'{' {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn po_match_close(b: &[u8], open: usize) -> Option<usize> {
    let mut depth = 1i32;
    let mut i = open + 1;
    let mut in_str = false;
    while i < b.len() {
        let c = b[i];
        if in_str {
            if c == b'\\' {
                i += 2;
                continue;
            }
            if c == b'"' {
                in_str = false;
            }
        } else if c == b'"' {
            in_str = true;
        } else if c == b'{' {
            depth += 1;
        } else if c == b'}' {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

fn po_stmt_start(b: &[u8], mut i: usize) -> bool {
    while i > 0 {
        i -= 1;
        let c = b[i];
        if (c as char).is_whitespace() {
            continue;
        }
        return c == b'{' || c == b'}' || c == b';';
    }
    true
}

fn po_parse_node(src: &str) -> Option<PoNode> {
    let b = src.as_bytes();
    let mut i = 0;
    while i < b.len() && (b[i] as char).is_whitespace() {
        i += 1;
    }
    let start = i;
    let open = po_find_open(b, i)?;
    let head = src[start..open].trim();
    let colon = head.find(':')?;
    let name = head[..colon].trim().trim_start_matches('#').to_string();
    let close = po_match_close(b, open)?;
    let (own, kids) = po_split_body(&src[open + 1..close]);
    Some(PoNode {
        name,
        src: format!("{} {{\n{}}}\n", head.trim_start_matches('#'), own),
        kids,
    })
}

fn po_split_body(body: &str) -> (String, Vec<PoNode>) {
    let b = body.as_bytes();
    let mut own = String::new();
    let mut kids = Vec::new();
    let (mut i, mut last) = (0usize, 0usize);
    while i < b.len() {
        let c = b[i];
        if c == b'"' {
            i += 1;
            while i < b.len() {
                if b[i] == b'\\' {
                    i += 2;
                    continue;
                }
                if b[i] == b'"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        if c == b'{' {
            i = po_match_close(b, i).map_or(i + 1, |x| x + 1);
            continue;
        }
        if c == b'#' && po_stmt_start(b, i) {
            if let Some(open) = po_find_open(b, i) {
                if let Some(close) = po_match_close(b, open) {
                    own.push_str(&body[last..i]);
                    if let Some(kid) = po_parse_node(&body[i..close + 1]) {
                        kids.push(kid);
                    }
                    last = close + 1;
                    i = close + 1;
                    continue;
                }
            }
        }
        i += 1;
    }
    own.push_str(&body[last..]);
    (own, kids)
}

// -- 点击绑定（host 会同时发 click 和 path-event，按帧去重） --

/// 一次物理点击最多占多少帧。低于这个间隔的重复触发一律当同一次点击。
///
/// 依据：点击事件的两个投递通道（`register_click` 和 `register_path_events`）
/// 都是 `UiEventKindV1::Click`，无法按类型区分，只能按时间聚。人手的双击间隔
/// 远大于 4 帧（60fps 下约 66ms），而通道之间的错位只会是 1~2 帧。
const PO_PRESS_FRAMES: u64 = 4;

/// 这次触发算不算「一次新的按键」。`prev` 是上次接受过的帧号（`u64::MAX` = 还没按过）。
fn po_press_is_new(prev: u64, f: u64) -> bool {
    if prev == u64::MAX {
        return true;
    }
    f.wrapping_sub(prev) >= PO_PRESS_FRAMES
}

/// 绑定一个按钮。`close = true` 表示这个按钮只负责关面板。
///
/// ⚠️ 两个坑（「按钮有一定概率点不开」就是这两个叠出来的）：
///
/// 1. **同一次点击可能被投递两次，且不一定同帧。** host 在同一个按钮上同时
///    触发 `register_click` 和 `register_path_events` 两个通道。旧代码只挡
///    「帧号完全相同」的重复，两者一旦落在相邻帧就各算一次 —— 而按钮动作是
///    翻转 `open = !open`，翻转两次就抵消回原状，表现为**点了没反应**，
///    且只在错位时发生 = 「有一定概率」。
///    对照实测：kpl_scout 的打开动作是 `open = true`（幂等），同一个 host、
///    同样的双通道注册，它的按钮从来没出过这个问题 —— 差别就在这里。
///    现在改成「按 `PO_PRESS_FRAMES` 帧聚成一次按键」，既挡住重复投递，
///    又保留开/关切换。
///
/// 2. **底部栏会被引擎整体重建。** kpl_scout 的日志里 `bind main.bottom.fp_btn`
///    出现了 1172 次（`button spawn FAILED` 0 次）——即每次重建后都得重新绑，
///    旧的 handler 随节点一起失效。所以绑定要跟着 `ui_exists` 走，不能只绑一次。
fn po_bind(ctx: &mut StableClient<'_>, st: &Arc<Mutex<PoState>>, path: &str, close: bool) {
    let last = Arc::new(AtomicU64::new(u64::MAX));
    let run = {
        let st = st.clone();
        let last = last.clone();
        move |c: &mut StableClient<'_>| {
            let f = st.lock().unwrap().frames;
            // 同一次按键：与上次接受过的按键相隔不足 PO_PRESS_FRAMES 帧。
            if !po_press_is_new(last.load(Ordering::SeqCst), f) {
                return;
            }
            last.store(f, Ordering::SeqCst);
            let mut s = st.lock().unwrap();
            s.clicks = s.clicks.saturating_add(1);
            if close {
                s.open = false;
            } else {
                s.open = !s.open;
                s.dirty = true;
            }
            let open = s.open;
            drop(s);
            if c.ui_exists(PO_UI_PATH) {
                c.ui_set_visible(PO_UI_PATH, open);
            }
        }
    };
    let r1 = run.clone();
    let ok1 = ctx.ui_register_click(path, "", move |c| r1(c));
    let r2 = run;
    let ok2 = ctx.ui_register_path_events(path, move |c| {
        if c.ui_current_event().map_or(true, |e| e.kind == Some(UiEventKindV1::Click)) {
            r2(c);
        }
    });
    // 两个通道都注册失败 = 这个按钮根本没接上，值得记一笔。
    if !ok1 && !ok2 {
        ctx.save_set_string("kpl_diag_po_btn", "both register failed");
    }
}

/// 底部按钮每次被引擎重建后都要重新绑。`po_ensure_ui` 里调用。
fn po_ensure_btn(ctx: &mut StableClient<'_>, st: &Arc<Mutex<PoState>>) {
    let exists = ctx.ui_exists(PO_BTN_PATH);
    if !exists {
        // 节点不在 ⇒ 下次绑定要重来（引擎重建底部栏时旧 handler 一起没了）。
        if st.lock().unwrap().btn_bound {
            st.lock().unwrap().btn_bound = false;
        }
        if ctx.ui_spawn_source("main.bottom", PO_BTN_SRC) {
            // spawn 成功这一帧节点还不能查询，绑定交给下一帧。
            st.lock().unwrap().btn_bound = false;
        }
        return;
    }
    if !st.lock().unwrap().btn_bound {
        po_bind(ctx, st, PO_BTN_PATH, false);
        let mut s = st.lock().unwrap();
        s.btn_bound = true;
        s.btn_binds = s.btn_binds.saturating_add(1);
    }
}

// -- 绘制：读服务端落盘的 16 行，填进原版样式的卡片 --

fn po_name(ctx: &StableClient<'_>, v: &str) -> String {
    v.parse::<usize>()
        .ok()
        .filter(|&id| id > 0)
        .and_then(|id| ctx.team_name(id))
        .unwrap_or_else(|| "待定".to_string())
}

fn po_logo(ctx: &StableClient<'_>, v: &str) -> Option<String> {
    v.parse::<usize>()
        .ok()
        .filter(|&id| id > 0)
        .and_then(|id| ctx.record_get_string(RecordKindV1::Team, id, "logo"))
}

/// 比分：-1 = 未打，写 "-"（和原版对阵卡一样）。
fn po_score(v: &str) -> String {
    match v.parse::<i64>() {
        Ok(n) if n >= 0 => n.to_string(),
        _ => "-".to_string(),
    }
}

/// 一行 = 一场：`(轮次, 日期, 队1名, 队2名, 比分1, 比分2, 队徽1, 队徽2)`。
struct PoCard {
    tag: String,
    date: String,
    t: [String; 2],
    s: [String; 2],
    logo: [Option<String>; 2],
}

fn po_read_card(ctx: &StableClient<'_>, line: &str) -> Option<PoCard> {
    let f: Vec<&str> = line.split('\t').collect();
    if f.len() < 6 {
        return None;
    }
    Some(PoCard {
        tag: f[1].to_string(),
        date: po_md(f[0]),
        t: [po_name(ctx, f[2]), po_name(ctx, f[3])],
        s: [po_score(f[4]), po_score(f[5])],
        logo: [po_logo(ctx, f[2]), po_logo(ctx, f[3])],
    })
}

fn po_redraw(ctx: &mut StableClient<'_>) {
    let shell = format!("{PO_UI_PATH}.panel");
    let board = ctx.save_get_string(PO_BOARD_KEY).unwrap_or_default();
    let done = board
        .lines()
        .skip(1)
        .filter(|l| l.split('\t').nth(4).and_then(|v| v.parse::<i64>().ok()).map_or(false, |v| v >= 0))
        .count();
    let state = if board.is_empty() {
        "季后赛尚未开始（45 场常规赛打完后生成 16 场对阵）".to_string()
    } else {
        format!("共 16 场 · 已结束 {done} 场 · 全部 BO7")
    };
    let _ = ctx.ui_set_text(&format!("{shell}.header.state"), &state);
    let cards: Vec<PoCard> = board
        .lines()
        .skip(1)
        .take(PO_ROWS)
        .filter_map(|l| po_read_card(ctx, l))
        .collect();
    for slot in 0..PO_ROWS {
        let base = format!("{shell}.r{slot}");
        let Some(c) = cards.get(slot) else {
            // 新赛季还没生成对阵：不留上一届的旧卡片。
            let _ = ctx.ui_set_visible(&base, false);
            continue;
        };
        let _ = ctx.ui_set_visible(&base, true);
        let _ = ctx.ui_set_text(&format!("{base}.tag"), &c.tag);
        let _ = ctx.ui_set_text(&format!("{base}.date"), &c.date);
        for i in 0..2 {
            let side = format!("{base}.team{i}");
            let _ = ctx.ui_set_text(&format!("{side}.name"), &c.t[i]);
            let _ = ctx.ui_set_text(&format!("{side}.score"), &c.s[i]);
            // 原生卡片里队徽是 logo_slot 的 image 子节点（槽提供深色圆角底）。
            let lpath = format!("{side}.logo_slot.logo");
            match &c.logo[i] {
                Some(l) => {
                    let _ = ctx.ui_set_team_logo(&lpath, l);
                    let _ = ctx.ui_set_visible(&lpath, true);
                }
                None => {
                    let _ = ctx.ui_set_visible(&lpath, false);
                }
            }
        }
    }
}

fn init(host: &StableHost) -> StableMod {
    host.log(LogLevel::Info, "[kpl_sab] naming build loaded");
    let mut decl = StableMod::new("kpl_sab");
    decl.set_server_extension(KplNaming);
    // 客户端面板：完整 16 场季后赛（原生页/日历只有 8 个卡位）。
    decl.set_extension(PoExt {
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
        })),
    });
    decl
}

declare_stable_mod!(init);

#[cfg(test)]
mod tests {
    use super::*;

    /// 几个单测都会动全局 tick / played 缓存（`OnceLock<Mutex<..>>`），
    /// `cargo test` 默认多线程跑，互相清缓存会让断言随机失败。所有碰缓存的
    /// 用例先拿这把锁，等价于串行执行。
    static CACHE_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn cache_test_guard() -> std::sync::MutexGuard<'static, ()> {
        CACHE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// UI 源必须能解析成「单节点 + 子节点树」，否则 spawn 会被 host 拒绝。
    /// 这里只做纯文本校验，不写任何文件。
    #[test]
    fn sources_parse_into_node_trees() {
        let names = |src: &str, label: &str| {
            let n = po_parse_node(src).unwrap_or_else(|| panic!("parse {label}"));
            assert!(!n.name.is_empty(), "{label}: empty node name");
            // 去掉子节点后的自身源里不能再出现 `#child:` 声明
            assert!(
                !n.src.contains("
  #"),
                "{label}: own source still declares children:
{}",
                n.src
            );
            (n, label.to_string())
        };
        let (root, _) = names(PO_ROOT_SRC, "root");
        assert_eq!(root.name, "po_ui");
        let (btn, _) = names(PO_BTN_SRC, "btn");
        assert_eq!(btn.name, "po_btn");
        let (shell, _) = names(PO_SHELL_SRC, "shell");
        assert_eq!(shell.kids.len(), 0);

        let header = po_parse_node(&po_header_src()).expect("header");
        let kids: Vec<&str> = header.kids.iter().map(|k| k.name.as_str()).collect();
        assert_eq!(kids, ["title", "sub", "state", "close"]);

        for slot in 0..PO_ROWS {
            let card = po_parse_node(&po_row_src(slot)).expect("card");
            assert_eq!(card.name, format!("r{slot}"));
            let kids: Vec<&str> = card.kids.iter().map(|k| k.name.as_str()).collect();
            assert_eq!(kids, ["card", "tag", "date", "team0", "divider", "team1"]);
            for team in card.kids.iter().filter(|k| k.name.starts_with("team")) {
                let sub: Vec<&str> = team.kids.iter().map(|k| k.name.as_str()).collect();
                // 队徽 image 必须是 logo_slot 的子节点（原版就是这个结构），
                // po_redraw 用的是 `teamX.logo_slot.logo`。
                assert_eq!(sub, ["logo_slot", "name", "score"]);
                let slot_kids: Vec<&str> =
                    team.kids[0].kids.iter().map(|k| k.name.as_str()).collect();
                assert_eq!(slot_kids, ["logo"]);
            }
        }
    }

    /// 名单数据自检：18 队齐全、名字不重、每个五人位置都至少有一人、
    /// 潜力不低于能力、能力不越界。改名单时这条测试会先炸，不用进游戏试。
    #[test]
    fn roster_data_is_sane() {
        const TEAMS: [&str; 18] = [
            "成都AG超玩会", "重庆狼队", "武汉eStarPro", "北京WB", "广州TTG", "佛山DRG",
            "苏州KSG", "济南RW侠", "上海EDG.M", "南通Hero久竞", "深圳DYG", "北京JDG",
            "杭州LGD.NBW", "上海RNG.M", "长沙TES.A", "西安WE", "深圳KLG", "桐乡情久",
        ];
        let mut seen: std::collections::HashSet<&str> = Default::default();
        for t in TEAMS {
            let r = roster_for(t).unwrap_or_else(|| panic!("{t} missing from roster_for"));
            for (li, players) in r.iter().enumerate() {
                assert!(!players.is_empty(), "{t} lane {li} has no player");
                for &(name, age, ovr, pot) in players.iter() {
                    assert!(!name.is_empty(), "{t}: empty name");
                    assert!(
                        seen.insert(name),
                        "{t}: duplicate name {name} (also used by another team)"
                    );
                    assert!((17..=40).contains(&age), "{t}/{name}: age {age} out of range");
                    assert!((40..=99).contains(&ovr), "{t}/{name}: ovr {ovr} out of range");
                    assert!(
                        pot >= ovr,
                        "{t}/{name}: potential {pot} below overall {ovr}"
                    );
                    assert!(pot <= 99, "{t}/{name}: potential {pot} > 99");
                }
            }
        }
    }

    /// 详情页 OVR = (除 ego 外的 11 项风格值 + 主分路) ÷ 12（大帅 81 实测反推）。
    /// 这条测试保证 `style_values` 写出来的数在每个分路、每个评分档位都对得上。
    #[test]
    fn style_values_reproduce_ovr() {
        for lane in [
            Lane::Top,
            Lane::Jungle,
            Lane::Mid,
            Lane::Bottom,
            Lane::Support,
        ] {
            for ovr in [40i64, 50, 62, 68, 70, 75, 80, 85, 88, 91, 92, 93, 95, 99] {
                let saturated = ovr >= 94;
                let v = style_values(lane, ovr);
                for &(_n, x) in v.iter() {
                    assert!((0..=100).contains(&x), "{lane:?} {ovr}: stat {x} out of 0..=100");
                }
                let sum: i64 = v
                    .iter()
                    .filter(|(n, _)| *n != "ego")
                    .map(|(_, x)| *x)
                    .sum::<i64>()
                    + ovr;
                assert_eq!(
                    sum % 12,
                    0,
                    "{lane:?} ovr {ovr}: sum {sum} not divisible by 12 -> {}",
                    sum as f64 / 12.0
                );
                assert_eq!(sum / 12, ovr, "{lane:?}: OVR would be {}", sum / 12);
                // 分路形状必须保留：本位置最看重的项不能低于它最不看重的项。
                // 94 分以上整片项都撞 100 上限，形状必然被压平，跳过。
                if !saturated {
                    let by = |name: &str| v.iter().find(|(n, _)| *n == name).unwrap().1;
                    match lane {
                        Lane::Top => assert!(by("judgement") > by("roaming")),
                        Lane::Jungle => assert!(by("roaming") > by("order")),
                        Lane::Mid => assert!(by("skill_hit") > by("order")),
                        Lane::Bottom => assert!(by("last_hit") > by("roaming")),
                        Lane::Support => assert!(by("order") > by("last_hit")),
                    }
                }
            }
        }
    }

    /// 奖金累加：亿量纲与原始量纲两种存储都要加对，且不能把整数加成浮点尾巴。
    #[test]
    fn prize_amount_scaling() {
        // 亿量纲（data_setting 里的 money=116）
        assert_eq!(add_amount("116", 10.0).as_deref(), Some("126"));
        assert_eq!(add_amount("116", 1.5).as_deref(), Some("117.5"));
        // 原始量纲（1 亿 = 1e8）
        assert_eq!(add_amount("11600000000", 10.0).as_deref(), Some("12600000000"));
        assert_eq!(
            add_amount("11600000000", 0.8).as_deref(),
            Some("11680000000")
        );
        // 0 / 读不到的异常值不能 panic
        assert_eq!(add_amount("0", 10.0).as_deref(), Some("10"));
        assert!(add_amount("not a number", 10.0).is_none());
    }

    /// 缓存层的纯逻辑不变量（不碰 host ctx，所以可以在这里直接跑）。
    /// 这几条对应「性能优化不能改行为」的底线：写 -> 失效、tick 清理互不干扰、
    /// 「打完」缓存的降级方向必须是「漏读成没打完」而不是反的。
    #[test]
    fn cache_invariants() {
        let _guard = cache_test_guard();
        // tick 缓存：写 Match 相关字段后对应条目必须消失。
        cache_clear();
        {
            let mut c = lock_tick();
            c.running.insert(7, Some("{\"End\":{}}".into()));
            c.match_side.insert((7, false), Some("{\"Normal\":1}".into()));
            c.match_side.insert((7, true), Some("{\"Normal\":2}".into()));
            c.match_date.insert(7, "2026-03-03T19:00:00".into());
            c.team_name.insert(11, "成都AG超玩会".into());
            c.comp_mids.insert(3, Some(vec![1, 2]));
            c.cn_comps.insert(false, vec![3]);
            c.sab = Some(None);
            c.real_teams = Some(vec![11]);
        }
        cache_invalidate(RecordKindV1::Match, 7);
        {
            let c = lock_tick();
            assert!(c.running.get(&7).is_none(), "running 未失效");
            assert!(c.match_side.get(&(7, false)).is_none(), "team1 未失效");
            assert!(c.match_side.get(&(7, true)).is_none(), "team2 未失效");
            assert!(c.match_date.get(&7).is_none(), "date 未失效");
            // 别的记录不受影响
            assert_eq!(c.team_name.get(&11).map(String::as_str), Some("成都AG超玩会"));
        }

        // 写 Team：队名/联赛/真队集合失效，容器派生结果不受牵连。
        cache_invalidate(RecordKindV1::Team, 11);
        {
            let c = lock_tick();
            assert!(c.team_name.get(&11).is_none());
            assert!(c.real_teams.is_none());
            assert_eq!(c.comp_mids.get(&3), Some(&Some(vec![1, 2])));
        }

        // 写 LeagueCompetition：容器缓存 + 派生集合全部失效。
        cache_clear();
        {
            let mut c = lock_tick();
            c.comp_mids.insert(3, Some(vec![1, 2]));
            c.cn_comps.insert(false, vec![3]);
            c.sab = Some(Some(SabComps { s: 1, a: 2, b: 3 }));
        }
        cache_invalidate(RecordKindV1::LeagueCompetition, 3);
        {
            let c = lock_tick();
            assert!(c.comp_mids.get(&3).is_none());
            assert!(c.cn_comps.is_empty());
            assert!(c.sab.is_none());
        }

        // cache_clear 只清 tick 缓存，「打完」缓存跨 tick 保留（这正是收益来源）。
        played_cache_reset();
        lock_played().done.insert(7);
        cache_clear();
        assert!(
            lock_played().done.contains(&7),
            "cache_clear 不应清掉跨 tick 的「打完」缓存"
        );

        // 写 Match 记录同时让「打完」缓存里的这一场失效（卡位赛会复用 Match）。
        cache_invalidate(RecordKindV1::Match, 7);
        assert!(!lock_played().done.contains(&7));

        // 保底清空：到周期就清掉（只会多读几次，不会误判）。
        played_cache_reset();
        lock_played().done.insert(7);
        for _ in 0..PLAYED_CACHE_MAX_TICKS {
            played_cache_age();
        }
        assert!(lock_played().done.is_empty(), "到达保底周期后应清空");

        // 收尾，别把状态漏给别的测试。
        played_cache_reset();
        cache_clear();
    }

    /// 两把缓存锁的加锁顺序必须是「先 tick 后 played」，否则和写路径构成环。
    /// 这里用真实线程并发地读写，跑不出死锁即通过（超时由测试框架兜底）。
    #[test]
    fn cache_locks_do_not_deadlock() {
        let _guard = cache_test_guard();
        played_cache_reset();
        cache_clear();
        let mut hs = Vec::new();
        for t in 0..4usize {
            hs.push(std::thread::spawn(move || {
                for i in 0..2000usize {
                    let mid = (t * 7 + i) % 50;
                    // 模拟读路径：played → （放开）→ tick → （放开）→ played
                    if !lock_played().done.contains(&mid) {
                        let raw = lock_tick().running.get(&mid).cloned();
                        let played = raw
                            .flatten()
                            .map(|s| s.contains("End"))
                            .unwrap_or(false);
                        if played {
                            lock_played().done.insert(mid);
                        }
                    }
                    // 模拟写路径：先 tick（内部作用域）再 played
                    cache_invalidate(RecordKindV1::Match, mid);
                    // 模拟 tick 边界
                    if i % 64 == 0 {
                        cache_clear();
                        played_cache_age();
                    }
                }
            }));
        }
        for h in hs {
            h.join().expect("缓存锁测试线程 panic");
        }
        played_cache_reset();
        cache_clear();
    }

    // ---------------- 国际杯种子分配表识别 ----------------
    //
    // `seed_table_ok` 全走 ReadProcessMemory 读本进程内存，所以能直接在测试里
    // 摆一张真表来验证：真实形状认得出，而挪了位置 / 无关内存必须判成 None
    // —— 误判会往野内存写数据，那是会把游戏写崩的。

    /// 在测试进程里摆一张 `Vec<InternationalSeedAllocation>`。
    ///
    /// `blob` 是一段够长的内存，表头摆在 `off`；条目放在一块**连续**的 `arr`
    /// 里（真实引擎也是连续 Vec），槽位 Vec 放在别的堆对象上，指针真的指向
    /// 它们 —— `seed_table_ok` 走的是完全真实的读取路径。
    struct FakeSeedTable {
        _slot_vecs: Vec<Vec<[u64; 3]>>,
        _arr: Vec<u64>,
        blob: Box<[u64; 0x1c000 / 8]>,
    }

    impl FakeSeedTable {
        /// `ty` 依次给每个条目；每组槽位是 `(region_id, count)` 列表。
        fn new(rows: &[(u64, [&[(u64, u64)]; 3])], off: usize) -> Self {
            let mut slot_vecs: Vec<Vec<[u64; 3]>> = Vec::new();
            let mut arr: Vec<u64> = vec![0; rows.len() * (0x58 / 8)];
            for (i, (ty, groups)) in rows.iter().enumerate() {
                let e = i * (0x58 / 8);
                arr[e + 0x48 / 8] = 2026; // 年份（已不再参与判定）
                arr[e + 0x50 / 8] = *ty;
                for (vi, g) in groups.iter().enumerate() {
                    let mut v: Vec<[u64; 3]> = g.iter().map(|&(r, c)| [r, c, 0]).collect();
                    v.shrink_to_fit();
                    arr[e + (0x08 + vi * 0x18) / 8] = v.as_ptr() as u64;
                    arr[e + (0x10 + vi * 0x18) / 8] = v.len() as u64;
                    slot_vecs.push(v);
                }
            }
            let mut blob = Box::new([0u64; 0x1c000 / 8]);
            blob[off / 8 - 1] = rows.len() as u64; // cap
            blob[off / 8] = arr.as_ptr() as u64; // ptr
            blob[off / 8 + 1] = rows.len() as u64; // len
            FakeSeedTable { _slot_vecs: slot_vecs, _arr: arr, blob }
        }
        fn base(&self) -> usize {
            self.blob.as_ptr() as usize
        }
    }

    /// 造一张「真实形状」的表：Masters 每赛区 4 队、Challengers 8 队。
    fn real_rows() -> [(u64, [&'static [(u64, u64)]; 3]); 3] {
        [
            (0, [&[(0, 4), (1, 4)], &[(2, 3), (3, 3), (4, 2)], &[]]),
            (1, [&[(0, 4), (1, 4)], &[(2, 3), (3, 3), (4, 2)], &[]]),
            (2, [&[(0, 8), (1, 8)], &[(2, 4), (3, 4)], &[]]),
        ]
    }

    /// 两个版本的真实偏移都必须认得出来 —— 这是 1.6.5 跨版本修复的核心保证。
    #[test]
    fn seed_table_recognised_at_every_known_offset() {
        for &off in SEED_OFFS {
            let t = FakeSeedTable::new(&real_rows(), off);
            let live = seed_table_ok(t.base(), off)
                .unwrap_or_else(|| panic!("偏移 0x{:x} 上应认得出", off));
            assert_eq!(live, 3, "偏移 0x{:x}: 三条记录都申请了队伍", off);
        }
    }

    /// 类型字节放宽到 1..=8 之后，1..=4（引擎建表方的真实入参范围）必须全认；
    /// 只有明显越界的值才判无效。旧版写死 `ty <= 3`，若引擎存的是 1..=4，
    /// 第四类赛事（西区）会让整张表被否掉 —— 修正永久静默失效。
    #[test]
    fn seed_table_accepts_every_engine_tournament_type() {
        static G0: &[(u64, u64)] = &[(0, 4), (1, 4)];
        static G1: &[(u64, u64)] = &[(2, 3), (3, 3)];
        for ty in 1u64..=4 {
            let rows: [(u64, [&[(u64, u64)]; 3]); 1] = [(ty, [G0, G1, &[]])];
            let t = FakeSeedTable::new(&rows, SEED_OFFS[1]);
            assert!(
                seed_table_ok(t.base(), SEED_OFFS[1]).is_some(),
                "类型 {} 必须认得出",
                ty
            );
        }
        // 9 以上仍然拒绝（随机内存防线）。
        let rows: [(u64, [&[(u64, u64)]; 3]); 1] = [(9, [G0, &[], &[]])];
        let t = FakeSeedTable::new(&rows, SEED_OFFS[1]);
        assert_eq!(seed_table_ok(t.base(), SEED_OFFS[1]), None, "越界类型应拒绝");
    }

    #[test]
    fn seed_table_rejects_wrong_offset_and_junk() {
        // 表头挪到列表外的位置：已知偏移上必须是 None，不能误改野内存。
        let t = FakeSeedTable::new(&real_rows(), 0x18110);
        assert_eq!(seed_table_ok(t.base(), 0x18110), Some(3), "挪过去的仍认得出");
        assert_eq!(seed_table_ok(t.base(), SEED_OFFS[0]), None, "错偏移不该命中");
        assert_eq!(seed_table_ok(t.base(), SEED_OFFS[1]), None, "错偏移不该命中");

        // 全零内存：len=0 ⇒ None。
        let zero = Box::new([0u64; 0x1c000 / 8]);
        let w = zero.as_ptr() as usize;
        for &off in SEED_OFFS {
            assert_eq!(seed_table_ok(w, off), None);
        }

        // 看起来像指针、但指向不可读地址的条目：也必须 None。
        let mut junk = Box::new([0u64; 0x1c000 / 8]);
        let off = SEED_OFFS[0];
        junk[off / 8 - 1] = 8;
        junk[off / 8] = 0x1000_0000_0000u64;
        junk[off / 8 + 1] = 8;
        assert_eq!(seed_table_ok(junk.as_ptr() as usize, off), None);
    }

    /// 槽位列表的结构校验：正常表通过，越界 / 超大数被拒。
    #[test]
    fn seed_slots_validate() {
        let v: Vec<[u64; 3]> = vec![[0, 6, 0], [1, 6, 0], [5, 4, 0]];
        assert_eq!(seed_slots_live(v.as_ptr() as u64, v.len() as u64), Some(3));
        let bad: Vec<[u64; 3]> = vec![[0, 99, 0]];
        assert_eq!(seed_slots_live(bad.as_ptr() as u64, bad.len() as u64), None);
        let bad_region: Vec<[u64; 3]> = vec![[77, 4, 0]];
        assert_eq!(
            seed_slots_live(bad_region.as_ptr() as u64, bad_region.len() as u64),
            None
        );
        // 空列表合法，但没有「申请队伍的赛区」
        assert_eq!(seed_slots_live(0, 0), Some(0));
    }

    /// 「季后赛」按钮的按键去重。
    ///
    /// 背景：host 对同一个按钮会同时走 `register_click` 和 `register_path_events`
    /// 两个通道，两者可能落在同一帧，也可能错开 1~2 帧。旧代码只挡「帧号完全
    /// 相同」，错帧时同一次点击被算两次，而按钮动作是翻转 —— 翻两次就抵消，
    /// 表现成「点了没反应」（也就是用户报的「有一定概率点不开」）。
    #[test]
    fn press_dedup_collapses_one_click() {
        // 第一次按下永远算数。
        assert!(po_press_is_new(u64::MAX, 100));
        // 同一帧的第二个通道：必须挡掉。
        assert!(!po_press_is_new(100, 100));
        // 错开 1~3 帧的第二个通道：也必须挡掉（旧代码在这里漏了）。
        for gap in 1..PO_PRESS_FRAMES {
            assert!(
                !po_press_is_new(100, 100 + gap),
                "gap={gap} should be the same click"
            );
        }
        // 隔开足够久 = 用户真的又点了一次。
        assert!(po_press_is_new(100, 100 + PO_PRESS_FRAMES));
        assert!(po_press_is_new(100, 400));
    }

    /// 杯赛诊断的截断必须按**字符**边界切：`groups` / `statistics` 里全是中文
    /// 队名和 emoji 一样的全角符号，按字节切会 panic（`&s[..n]` 落在 UTF-8
    /// 中间），一 panic 整个诊断函数就炸在 tick 里。这里用「多字节字符恰好
    /// 跨过上限」的字符串钉住行为。
    #[test]
    fn cup_dump_clip_respects_char_boundary() {
        // 每个汉字 3 字节；cap=4 会落在第 2 个字中间。
        let s = "成都AG超玩会";
        let got = clip_chars(s, 4);
        assert!(got.starts_with("成都"), "截断后必须仍是合法 UTF-8：{got}");
        // 不超上限时原样返回，不追加省略号。
        assert_eq!(clip_chars("abc", 10), "abc");
        assert_eq!(clip_chars("", 0), "");
        // 超上限时必须带上「截断」提示 —— 否则读文件的人会把残缺 JSON
        // 当成「引擎字段本来就长这样」。
        assert!(got.contains("截断"), "截断必须留痕：{got}");
    }

    /// 挂名队不许靠「0 胜」混进前 6（2026-11-01 实测的脏数据当夹具）。
    ///
    /// 真实 S 组那一份：Hero 2-3、DRG 0-5 是真队，中间 4 支 0-0 是挂名队。
    /// 旧代码只按胜场排，0-0 挂名队的场次差是 0，压过 0-5 的 DRG，
    /// 于是 `po_plan` 的 `s[0..6]` 里塞进了 4 支挂名队。
    #[test]
    fn filler_teams_never_outrank_real_teams() {
        let real = |team, win, lose, sw, sl| StandRow {
            team,
            win,
            lose,
            set_win: sw,
            set_lose: sl,
        };
        let mut rows = vec![
            real(70, 5, 0, 15, 1),   // AG 5-0
            real(50, 3, 2, 11, 6),   // TTG 3-2
            real(53, 3, 2, 10, 12),  // WB 3-2
            real(51, 2, 3, 8, 11),   // 狼队 2-3
            real(11, 2, 3, 8, 13),   // Hero 2-3
            real(72, 0, 5, 6, 15),   // DRG 0-5 ← 旧代码把它挤到第 10
            real(18, 0, 0, 0, 0),    // DSM 挂名
            real(59, 0, 0, 0, 0),    // YTG 挂名
            real(77, 0, 0, 0, 0),    // SDG 挂名
            real(78, 0, 0, 0, 0),    // HZ 挂名
        ];
        let filler: HashMap<usize, bool> = [
            (18, true),
            (59, true),
            (77, true),
            (78, true),
        ]
        .into_iter()
        .collect();

        rank_rows(&mut rows, &filler);

        // 前 6 名必须全是真队 —— 这是 `po_plan` 取季后赛席位的范围。
        let top6: Vec<usize> = rows[..6].iter().map(|r| r.team).collect();
        assert_eq!(
            top6,
            vec![70, 50, 53, 51, 11, 72],
            "前 6 应为 AG/TTG/WB/狼队/Hero/DRG，实际 {top6:?}"
        );
        // 0-5 的 DRG 必须排在 4 支 0-0 挂名队前面。
        let drg_pos = rows.iter().position(|r| r.team == 72).unwrap();
        for f in [18, 59, 77, 78] {
            let p = rows.iter().position(|r| r.team == f).unwrap();
            assert!(drg_pos < p, "0-5 真队 DRG 应排在 0-0 挂名队 team={f} 前面");
        }
    }

    /// 数据包自检的判据必须和真正的分组逻辑同一套口径：`roster_for` 白名单。
    /// 这里是「只装 kpl_sab」场景的锁：原版英文队名一个都不能被认成真队，
    /// 否则自检会误报「数据包在位」，玩家又回到「赛制不生效但没人告诉他」。
    #[test]
    fn data_pack_check_uses_roster_whitelist() {
        // 原版 base_unpacked 的 CN/JP 四个联赛队名（实测 dump）。
        let vanilla = [
            "Phantom Worlords",
            "Lucky Kings",
            "Celestial Spartans",
            "Ember Griffins",
            "Solstice Oni",
        ];
        for n in vanilla {
            assert!(!is_real_kpl(n), "原版队名 {n} 不该被认成 KPL 真队");
        }
        // 18 支真 KPL 队必须全部认得出（自检阈值 >= 18 才有意义）。
        let real = [
            "成都AG超玩会", "重庆狼队", "武汉eStarPro", "北京WB", "广州TTG", "佛山DRG",
            "苏州KSG", "济南RW侠", "上海EDG.M", "南通Hero久竞", "深圳DYG", "北京JDG",
            "杭州LGD.NBW", "上海RNG.M", "长沙TES.A", "西安WE", "深圳KLG", "桐乡情久",
        ];
        for n in real {
            assert!(is_real_kpl(n), "真 KPL 队 {n} 必须被认出（否则自检阈值永远达不到）");
        }
        // 挂名队是凑数空壳：必须能被 `is_filler_team` 认出，但不能算进真队数，
        // 否则「只装 kpl_sab」时 12 挂名队不在场，计数也不会 <= 0，自检失去意义。
        assert_eq!(FILLER_TEAM_NAMES.len(), 12, "挂名队列表应为 12 支");
        for n in FILLER_TEAM_NAMES {
            assert!(!is_real_kpl(n), "挂名队 {n} 不能被算成真队");
        }
    }
}
