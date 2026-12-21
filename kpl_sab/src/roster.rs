use crate::*;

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
pub(crate) type P = (&'static str, i64, i64, i64);

pub(crate) fn roster_for(team: &str) -> Option<[&'static [P]; 5]> {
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
pub(crate) enum Lane {
    Top,
    Jungle,
    Mid,
    Bottom,
    Support,
}

impl Lane {
    pub(crate) fn from_usize(i: usize) -> Lane {
        match i {
            0 => Lane::Top,
            1 => Lane::Jungle,
            2 => Lane::Mid,
            3 => Lane::Bottom,
            _ => Lane::Support,
        }
    }
    pub(crate) fn stat_path(self) -> &'static str {
        match self {
            Lane::Top => "stat.top",
            Lane::Jungle => "stat.jungle",
            Lane::Mid => "stat.mid",
            Lane::Bottom => "stat.bottom",
            Lane::Support => "stat.support",
        }
    }
    pub(crate) fn style(self) -> [(&'static str, i64); 12] {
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

pub(crate) fn lane_of(ctx: &StableServerCtx<'_>, id: usize) -> Lane {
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

pub(crate) fn team_name_of(ctx: &StableServerCtx<'_>, id: usize) -> Option<String> {
    let tid = ctx
        .record_get_json(RecordKindV1::Athlete, id, "contract.InContract.team_id")
        .and_then(|s| s.parse::<usize>().ok())?;
    // 返回标准身份名（改名自愈：被玩家改过名的真队按 logo 认回 roster 名）。
    Some(canonical_team_name(ctx, tid))
}

/// 选手的真实成长上限。游戏里存在 `Athlete.hidden.potential`，训练成长和
/// 「成长可能性」评级都按它算；球探看到的 `potential_estimate_low/high` 只是
/// 侦察出来的区间，不动它，这样球探报告仍然是「区间」而不是精确值。
pub(crate) fn set_potential(ctx: &mut StableServerCtx<'_>, id: usize, pot: i64) {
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
pub(crate) fn style_values(lane: Lane, ovr: i64) -> [(&'static str, i64); 12] {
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
pub(crate) fn set_stats(ctx: &mut StableServerCtx<'_>, id: usize, ovr: i64, lane: Lane) {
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
pub(crate) fn write_role_stats(ctx: &mut StableServerCtx<'_>, id: usize, ovr: i64, li: usize) {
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

pub(crate) fn apply(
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

/// 18 支 KPL 名单里的全部真人选手名集合（跨转会保留，含 `Fly` / `Ming` / `Silver` / `小A` 等含英文字母 ID）。
pub(crate) fn all_kpl_roster_names() -> HashSet<&'static str> {
    let mut out = HashSet::new();
    for &(_, team) in KPL_LOGO_NAMES {
        if let Some(lanes) = roster_for(team) {
            for lane in lanes {
                for &(n, _, _, _) in lane {
                    out.insert(n);
                }
            }
        }
    }
    out
}

/// 名单里的某个名字属于哪条分路 + 评分。
pub(crate) fn roster_lane_of(team: &str, name: &str) -> Option<(usize, i64)> {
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

pub(crate) fn rename_china(ctx: &mut StableServerCtx<'_>) {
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
pub(crate) fn fix_roles(ctx: &mut StableServerCtx<'_>) {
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
pub(crate) const BENCH_NAMES: &[&str] = &[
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
pub(crate) fn rename_bench(ctx: &mut StableServerCtx<'_>) {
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
pub(crate) fn make_trainee(ctx: &mut StableServerCtx<'_>, id: usize) {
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
pub(crate) const CN_NAMES: &[&str] = &[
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

pub(crate) fn cn_name_pool() -> Vec<String> {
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
pub(crate) fn is_legacy_generated(name: &str) -> bool {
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
pub(crate) fn solo_region(j: &str) -> Option<i64> {
    let pat = "\"region_id\":";
    let i = j.find(pat)? + pat.len();
    let rest = &j[i..];
    let end = rest
        .find(|c: char| c == ',' || c == '}' || c == ']')
        .unwrap_or(rest.len());
    rest[..end].trim().parse().ok()
}

/// League id -> region id.
pub(crate) fn league_regions(ctx: &mut StableServerCtx<'_>) -> HashMap<usize, i64> {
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
pub(crate) fn cn_team_table(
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
                // 标准身份名（被玩家改名的真队经 logo 认回 roster 名，见 Seat 层）。
                let name = canonical_team_name(ctx, tid);
                (region == 1 || region == 5, name)
            });
        m.insert(tid, entry);
    }
    m
}

/// 中国赛区归属：`None` = 不是中国赛区；`Some("")` = 中国赛区的自由球员；
/// `Some(队名)` = 中国赛区某支队伍的选手。region 1 = 中国，region 5 = 原日本
/// 赛区（本 mod 里被改成了 B 组 / K 甲）。
pub(crate) fn cn_team_of(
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

pub(crate) fn rename_cn_all(ctx: &mut StableServerCtx<'_>) {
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
    let kpl_roster_names = all_kpl_roster_names();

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
        // roster_for 里的真实 KPL 名字（如 "Fly" / "Ming" / "Silver" / "小A"）跨转会到自建队、
        // 其它 CN 队或自由人池后也永远保留，不会被 `english` 判据误改名。
        let real_roster = (!team.is_empty() && roster_lane_of(&team, &name).is_some())
            || kpl_roster_names.contains(name.as_str());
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

pub(crate) fn parse_ids(json: &str) -> Vec<usize> {
    json.split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse::<usize>().ok())
        .collect()
}

/// 从 `LeagueCompetition.matches` 里筛出应设为常规赛 BO5（`need_win = 3`）的场次：
/// 排除 `maybe_cards` 追加进 S 组容器尾部的卡位赛 `card_mids`（它们是 BO7）。
pub(crate) fn league_regular_mids_for_bo(mids: &[usize], card_mids: &[usize]) -> Vec<usize> {
    if card_mids.is_empty() {
        return mids.to_vec();
    }
    mids.iter()
        .copied()
        .filter(|m| !card_mids.contains(m))
        .collect()
}

/// Set BO5 (need_win=3) for league regular matches and BO7 (need_win=4) for playoffs,
/// plus BO5 group stage and BO7 knockout stage for Champions (Annual Finals).
///
/// ⚠️ S 组容器在第二轮结束后会被 `maybe_cards` 往 `matches` 尾部追加 4 场 BO7 卡位赛
/// （存键 `card_mids_{season_tag}`）；这里必须排除它们，否则在卡位赛窗口期读档或触发
/// `SeasonRollover` 会把卡位赛静默覆盖回 BO5（`need_win = 3`）。
pub(crate) fn set_bo(ctx: &mut StableServerCtx<'_>) {
    for cid in ctx.record_ids(RecordKindV1::LeagueCompetition) {
        if let Some(m) = ctx.record_get_json(RecordKindV1::LeagueCompetition, cid, "matches") {
            let mids = parse_ids(&m);
            let card_mids = mids
                .first()
                .and_then(|&tag| save_id_list(ctx, &format!("card_mids_{}", tag)))
                .unwrap_or_default();
            for mid in league_regular_mids_for_bo(&mids, &card_mids) {
                set_need_win(ctx, mid, "3");
            }
        }
        if let Some(p) = ctx.record_get_json(RecordKindV1::LeagueCompetition, cid, "playoffs") {
            for mid in parse_ids(&p) {
                set_need_win(ctx, mid, "4");
            }
        }
    }
    set_champions_bo(ctx);
}

/// 年总杯赛（`Champions` 容器）：小组赛 BO5（`need_win = 3`），淘汰赛 BO7（`need_win = 4`）。
///
/// 保护闸：
///   1. 已 `finalized` 的历史届不动；
///   2. 被 `maybe_discard_extra_champions` 送去 `2099` 孤儿区的废弃场次不动；
///   3. 已打完（`is_played`）或已开局（`replays` 非空）的比赛绝不中途改局数。
pub(crate) fn set_champions_bo(ctx: &mut StableServerCtx<'_>) {
    let tc_ids = tour_comp_ids(ctx);
    let tc_done = lock_played()
        .champ_bo_tc_done
        .as_ref()
        .map_or(false, |d| *d == tc_ids);
    if tc_done {
        return;
    }
    let comps = champions_comps(ctx);
    let mut all_settled = true;
    for cid in comps {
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
        let tms = ctx
            .record_get_json(
                RecordKindV1::TournamentCompetition,
                cid,
                "tournament_matches",
            )
            .map(|j| parse_ids(&j))
            .unwrap_or_default();
        if gms.is_empty() || tms.is_empty() {
            // 尚未抽签填满小组/淘汰赛槽位：不能整批锁定，等抽签后继续设置。
            all_settled = false;
        }
        let sig = (cid, gms.len(), tms.len());
        let already = lock_played().champ_bo_done.contains(&sig);
        if already {
            continue;
        }
        for (mids, want) in [(&gms, "3"), (&tms, "4")] {
            for &mid in mids {
                if match_date(ctx, mid).starts_with("2099") || match_has_any_set(ctx, mid) {
                    continue;
                }
                set_need_win(ctx, mid, want);
            }
        }
        lock_played().champ_bo_done.insert(sig);
    }
    if all_settled {
        lock_played().champ_bo_tc_done = Some(tc_ids);
    }
}

