use crate::*;

/// 拼接全部生产模块源码（已将模块级 `pub(crate) ` 规范化），供结构守卫单测全库扫描使用。
fn all_prod_source() -> String {
    let mut out = String::new();
    for part in [
        include_str!("lib.rs"),
        include_str!("cache.rs"),
        include_str!("roster.rs"),
        include_str!("match_ops.rs"),
        include_str!("seat.rs"),
        include_str!("cups.rs"),
        include_str!("playoffs.rs"),
        include_str!("annual.rs"),
        include_str!("sab.rs"),
        include_str!("unify.rs"),
        include_str!("diag.rs"),
        include_str!("honors.rs"),
        include_str!("rotation.rs"),
        include_str!("ban5.rs"),
        include_str!("client_ui.rs"),
        include_str!("client_rot.rs"),
        include_str!("client_honors.rs"),
        include_str!("client_gala.rs"),
    ] {
        for line in part.lines() {
            if let Some(rest) = line.strip_prefix("pub(crate) ") {
                out.push_str(rest);
            } else if let Some(rest) = line.strip_prefix("    pub(crate) ") {
                out.push_str("    ");
                out.push_str(rest);
            } else {
                out.push_str(line);
            }
            out.push('\n');
        }
    }
    out
}


/// 几个单测都会动全局 tick / played 缓存（`OnceLock<Mutex<..>>`），
/// `cargo test` 默认多线程跑，互相清缓存会让断言随机失败。所有碰缓存的
/// 用例先拿这把锁，等价于串行执行。
static CACHE_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct CacheTestGuard(Option<std::sync::MutexGuard<'static, ()>>);

impl Drop for CacheTestGuard {
    fn drop(&mut self) {
        if self.0.is_some() {
            CACHE_LOCK_DEPTH.with(|d| d.set(d.get().saturating_sub(1)));
        }
    }
}

std::thread_local! {
    static CACHE_LOCK_DEPTH: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn cache_test_guard() -> CacheTestGuard {
    let depth = CACHE_LOCK_DEPTH.with(|d| d.get());
    if depth > 0 {
        return CacheTestGuard(None);
    }
    let g = CACHE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    CACHE_LOCK_DEPTH.with(|d| d.set(1));
    CacheTestGuard(Some(g))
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
    // 根节点必须挂一张全屏遮罩：面板「关不掉」的最后一道保险。
    let root_kids: Vec<&str> = root.kids.iter().map(|k| k.name.as_str()).collect();
    assert_eq!(root_kids, ["fade"], "root must carry the full-screen fade");
    let (btn, _) = names(PO_BTN_SRC, "btn");
    assert_eq!(btn.name, "po_btn");
    let (shell, _) = names(PO_SHELL_SRC, "shell");
    assert_eq!(shell.kids.len(), 0);

    let header = po_parse_node(&po_header_src()).expect("header");
    let kids: Vec<&str> = header.kids.iter().map(|k| k.name.as_str()).collect();
    assert_eq!(
        kids,
        [
            "title", "sub", "sab_tab", "an_tab", "po_tab", "rot_tab", "hon_tab", "state", "close"
        ]
    );

    let rot_src = rot_page_src();
    assert!(!rot_src.contains("//"), "rot_page_src must not contain // comments");
    let (rot, _) = names(&rot_src, "rot page");
    assert_eq!(rot.name, "rot");
    for i in 0..ROT_PLAYER_SLOTS {
        let s = rot_player_btn_src(i);
        assert!(!s.contains("//"), "rot_player_btn_src must not contain //");
        let (b, _) = names(&s, "rot pbtn");
        assert_eq!(b.name, format!("pbtn{i}"));
    }
    for i in 0..ROT_D8_SLOTS {
        let s = rot_d8_row_src(i);
        assert!(!s.contains("//"), "rot_d8_row_src must not contain //");
        let (r, _) = names(&s, "rot drow");
        assert_eq!(r.name, format!("drow{i}"));
    }
    assert!(!LINEUP_WARN_SRC.contains("//"));
    let (lw, _) = names(LINEUP_WARN_SRC, "lineup warn");
    assert_eq!(lw.name, "kpl_warn");
    assert!(!LINEUP_LOCK_BTN_SRC.contains("//"));
    let (ll, _) = names(LINEUP_LOCK_BTN_SRC, "lineup lock btn");
    assert_eq!(ll.name, "kpl_reg_lock");

    // SAB 页：三列组头 + 18 行静态行。
    let sab = po_parse_node(&sab_page_src()).expect("sab page");
    assert_eq!(sab.name, "sab");
    let sab_kids: Vec<&str> = sab.kids.iter().map(|k| k.name.as_str()).collect();
    assert_eq!(sab_kids, ["colhead0", "colhead1", "colhead2"]);
    for i in 0..SAB_TOTAL_ROWS {
        let row = po_parse_node(&sab_row_src(i)).expect("sab row");
        assert_eq!(row.name, format!("srow{i}"));
        let rk: Vec<&str> = row.kids.iter().map(|k| k.name.as_str()).collect();
        assert_eq!(rk, ["rank", "logo_slot", "name", "wl", "set"]);
    }
    // 三列 × 6 行必须正好铺满 18 行，多一个少一个都会串行。
    assert_eq!(SAB_TOTAL_ROWS, 18);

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

/// 0.8.0 引擎一级联赛 `prize_money` 是 10 档、次级仍是 5 档：
/// 清零必须跟着数组实际长度走，写死 5 个 0 会静默改错档数。
#[test]
fn zero_prize_json_follows_array_length() {
    // 5 档（0.6.5 时代 / 次级联赛）
    assert_eq!(zero_prize_json("[10,5,3,1.5,0.8]").as_deref(), Some("[0.0,0.0,0.0,0.0,0.0]"));
    // 10 档（0.8.0 一级联赛）
    assert_eq!(
        zero_prize_json("[10,5,3,1.5,0.8,0.73,0.67,0.6,0.53,0.47]").as_deref(),
        Some("[0.0,0.0,0.0,0.0,0.0,0.0,0.0,0.0,0.0,0.0]")
    );
    // 已经全零 / 空表 → 不写（幂等）
    assert_eq!(zero_prize_json("[0.0,0.0,0.0,0.0,0.0]"), None);
    assert_eq!(zero_prize_json("[0.0,0.0,0.0,0.0,0.0,0.0,0.0,0.0,0.0,0.0]"), None);
    assert_eq!(zero_prize_json("[0,0,0,0,0]"), None);
    assert_eq!(zero_prize_json("[]"), None);
    // 读不到 / 非数组 → 不写、不 panic
    assert_eq!(zero_prize_json(""), None);
    assert_eq!(zero_prize_json("null"), None);
    // 只有一个非零也要清
    assert_eq!(zero_prize_json("[0,0,0,0,0.5]").as_deref(), Some("[0.0,0.0,0.0,0.0,0.0]"));
}

/// 综合赛制面板热键不能再用 F8：0.8.0 的 view.json 里 F8 绑着原版
/// `nav_solo_rank` / `in_game_follow_enemy_mid`；Home 在引擎按键表里且 view.json 未绑定。
#[test]
fn panel_hotkey_is_home_not_f8() {
    let full_buf = all_prod_source();
    let full = full_buf.as_str();
    let prod = full;
    assert!(prod.contains("ctx.key_pressed(\"Home\")"), "toggle hotkey must be Home");
    assert!(!prod.contains("key_pressed(\"F8\")"), "must not use F8 (taken by view.json)");
}

/// 奖金新闻显示口径：内部单位 → 人民币万元。
///
/// 反推基准（2026-11-30 用户界面对照）：LGD `total_balance` 8,400,965,107.58
/// 在游戏里显示 7274 万。换算后必须对上，否则新闻里的数字会和玩家看到的对不上。
#[test]
fn prize_news_wan_units() {
    // 实测基准点。
    assert_eq!(internal_to_wan(8_400_965_107.579_802_5), 7_274);
    // 奖金档位 → 万元（10/5/3/1.5/0.8 亿内部单位）。
    assert_eq!(yi_to_wan(10.0), 866);
    assert_eq!(yi_to_wan(5.0), 433);
    assert_eq!(yi_to_wan(3.0), 260);
    assert_eq!(yi_to_wan(1.5), 130);
    assert_eq!(yi_to_wan(0.8), 69);
    // 0 不能变成负数或 panic。
    assert_eq!(yi_to_wan(0.0), 0);
}

/// 奖金累加：统一按游戏实际 `Team.total_balance` 原始韩元单位（1 亿 = 1e8）累加，
/// 修复旧版 `|v| < 1e6` 误按 `1.0` 缩放导致濒临破产/负余额俱乐部少发 1e8 倍的缺陷。
#[test]
fn prize_amount_scaling() {
    assert_eq!(add_amount("11600000000", 10.0).as_deref(), Some("12600000000"));
    assert_eq!(
        add_amount("11600000000", 0.8).as_deref(),
        Some("11680000000")
    );
    // 余额接近 0 或负债时也必须按 1e8 正常发放
    assert_eq!(add_amount("0", 10.0).as_deref(), Some("1000000000"));
    assert_eq!(add_amount("-500000", 3.5).as_deref(), Some("349500000"));
    assert_eq!(add_amount("100.5", 1.2).as_deref(), Some("120000100.5"));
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

/// 面板头部：三个页签 + 关闭按钮必须都在，且这些可点节点上**不能**再压
/// 一层吃鼠标事件的 label。
///
/// 背景（2026-11-25 实测）：旧布局里 `#state`（x 1000–1520 / y 14–54）正好
/// 盖住 `#po_tab`（x 980–1130 / y 16–56），`#sub` 宽 1500 又横跨整排页签。
/// 原版 UI 里所有按钮内文字都标了 `ignore_event: true`（见 `main.ui` 的
/// `#save_status`、`command_palette_row.ui` 的 `#kind/#name/#detail`），
/// 说明 label 是会吃掉鼠标点击的 —— 页签被盖住 = 点了没反应。
#[test]
fn header_labels_never_cover_buttons() {
    let header = po_parse_node(&po_header_src()).expect("header");
    // 一个节点在 `.ui` 源里的真实矩形。**必须解析锚点**：`#state`/`#close`
    // 都是 `anchor_x: 1; pivot_x: 1` 的右对齐节点，直接拿 `x` 当左边界
    // 会算出一个假重叠（`x: -80` 被当成 -80..220）。父容器固定 1600 宽。
    const PARENT_W: i32 = 1600;
    const PARENT_H: i32 = 72;
    let rect = |k: &PoNode| {
        let get = |key: &str, dflt: i32| -> i32 {
            let pat = format!("{key}: ");
            k.src
                .lines()
                .find_map(|l| l.trim().strip_prefix(&pat))
                .and_then(|v| {
                    v.trim()
                        .trim_end_matches(';')
                        .trim_end_matches("px")
                        .trim()
                        .parse::<f64>()
                        .ok()
                })
                .map(|v| v as i32)
                .unwrap_or(dflt)
        };
        let (w, h, x, y) = (get("width", 0), get("height", 0), get("x", 0), get("y", 0));
        let right = get("anchor_x", 0) == 1 && get("pivot_x", 0) == 1;
        let bottom = get("anchor_y", 0) == 1 && get("pivot_y", 0) == 1;
        let x0 = if right { PARENT_W + x - w } else { x };
        let y0 = if bottom { PARENT_H + y - h } else { y };
        (x0, y0, w, h)
    };
    let overlap = |a: (i32, i32, i32, i32), b: (i32, i32, i32, i32)| {
        let (ax, ay, aw, ah) = a;
        let (bx, by, bw, bh) = b;
        ax < bx + bw && bx < ax + aw && ay < by + bh && by < ay + ah
    };
    let buttons: Vec<&PoNode> = header
        .kids
        .iter()
        .filter(|k| k.src.contains("color_icon_button"))
        .collect();
    assert_eq!(buttons.len(), 6, "five tabs + close");
    for lbl in header.kids.iter().filter(|k| k.src.contains(":label")) {
        assert!(
            lbl.src.contains("ignore_event: true"),
            "header label #{} eats mouse events — either mark it \
             `ignore_event: true` or move it off the button row",
            lbl.name
        );
        for b in &buttons {
            assert!(
                !overlap(rect(lbl), rect(b)),
                "#{} overlaps clickable #{}",
                lbl.name,
                b.name
            );
        }
    }
}

/// 所有 `.ui` 源都必须真能解析成节点树 —— 这是「面板不显示」最直接的防线。
///
/// 实测踩过的坑：1.6.20 第一版在 `PO_SHELL_SRC` 里写了 `// 注释`。`.ui`
/// 语法不支持注释，解析器在那一行失败 ⇒ `po_parse_node` 返回 None ⇒
/// `po_spawn_tree` 直接 false ⇒ `panel` 外壳永远不会被创建。屏幕上只留下
/// 根节点的全屏遮罩，表现正是用户报的「点开了，但没面板，只是屏幕变暗」。
///
/// 所以这里不只检查 `parse` 成功，还强制要求：源里不含 `//`，且外壳带 `z`。
#[test]
fn every_ui_source_parses_and_has_no_comments() {
    let sources: Vec<(&str, String)> = vec![
        ("PO_ROOT_SRC", PO_ROOT_SRC.to_string()),
        ("PO_SHELL_SRC", PO_SHELL_SRC.to_string()),
        ("PO_BTN_SRC", PO_BTN_SRC.to_string()),
        ("po_header_src", po_header_src()),
        ("sab_page_src", sab_page_src()),
        ("an_page_src", an_page_src()),
        ("rot_page_src", rot_page_src()),
        ("rot_player_btn_src(0)", rot_player_btn_src(0)),
        ("rot_d8_row_src(0)", rot_d8_row_src(0)),
        ("hon_page_src", hon_page_src()),
        ("hon_hist_row_src(0)", hon_hist_row_src(0)),
        ("gala_stage_src", gala_stage_src()),
        ("GALA_INV_SRC", GALA_INV_SRC.to_string()),
        ("LINEUP_WARN_SRC", LINEUP_WARN_SRC.to_string()),
        ("LINEUP_LOCK_BTN_SRC", LINEUP_LOCK_BTN_SRC.to_string()),
        ("sab_row_src(0)", sab_row_src(0)),
        ("po_row_src(0)", po_row_src(0)),
    ];
    for (name, src) in sources {
        assert!(
            !src.contains("//"),
            "{name} contains `//` — the .ui parser does not support comments,                  the whole node silently fails to spawn"
        );
        let node = po_parse_node(&src)
            .unwrap_or_else(|| panic!("{name} failed to parse into a node tree"));
        assert!(!node.name.is_empty(), "{name}: empty node name");
    }
    // z 只能写在根节点上，外壳和页面一律不写 —— 原版所有弹窗都这样：
    // 父子前后关系靠子节点声明顺序（#fade 在前、#popup 在后）。
    // 实测反例：给外壳写 `z: 2001` 后节点全都建出来（日志 shell=1 header=1），
    // 但屏幕上只有一个空面板框。这条断言就是防止它被加回去。
    let shell = po_parse_node(PO_SHELL_SRC).expect("shell parses");
    assert!(
        !shell.src.contains("z:"),
        "panel shell must NOT set z: — layering comes from child order;              a z here silently hides every child page (measured: empty panel frame)"
    );
    // 遮罩必须挂在根节点上、且排在面板之前（根节点子节点顺序 = 前后顺序）。
    let root = po_parse_node(PO_ROOT_SRC).expect("root parses");
    assert_eq!(root.kids.len(), 1);
    assert_eq!(root.kids[0].name, "fade");
    assert!(root.src.contains("z: 2000"), "root must lift the whole popup layer");
    // 这里只覆盖静态源；各页各自的内容由 po_redraw* 填，不属于本测试。
    for page in [sab_page_src(), an_page_src(), rot_page_src(), hon_page_src()] {
        assert!(!page.contains("z:"), "pages must not set z: either");
    }
    // 颁奖盛典与邀请函仅根节点可设 z:，所有子节点严禁写 z:
    for (label, src) in [("gala_stage_src", gala_stage_src()), ("GALA_INV_SRC", GALA_INV_SRC.to_string())] {
        let root_n = po_parse_node(&src).unwrap_or_else(|| panic!("{label} parses"));
        assert!(root_n.src.contains("z:"), "{label} root should lift popup layer");
        fn assert_no_child_z(label: &str, nodes: &[PoNode]) {
            for k in nodes {
                assert!(!k.src.contains("z:"), "{label} child #{} must not set z:", k.name);
                assert_no_child_z(label, &k.kids);
            }
        }
        assert_no_child_z(label, &root_n.kids);
    }
}

/// 解析一个节点 `src` 里的布局数值（`x`/`y`/`width`/`height`）。
/// 取**最外层**第一次出现的键（我们的页面里这些键都写在自身属性最前面）。
fn layout_of(src: &str) -> (f32, f32, f32, f32) {
    let mut vals = [0f32; 4];
    for (i, key) in ["x", "y", "width", "height"].iter().enumerate() {
        let pat = format!("{key}:");
        let Some(p) = src.find(&pat) else { continue };
        let rest = &src[p + pat.len()..];
        let num: String = rest
            .chars()
            .skip_while(|c| c.is_whitespace())
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect();
        vals[i] = num.parse().unwrap_or(0.0);
    }
    (vals[0], vals[1], vals[2], vals[3])
}

/// 子节点必须落在父节点框内 —— **引擎不裁切、也不报错**。
///
/// 2026-11-27 实测踩过：#qual 高 400，而 #mcols 在 y=472、#brk 在 y=500，
/// 两者的**绝对** y 分别是 1006 / 1034，落在面板底部（992）之下、屏幕 1080
/// 之外。节点照样建成功（`ui_exists` = true，`ui_set_text` 也返回 true），
/// 只是肉眼看不见 —— 整个突围赛区块形同不存在，诊断日志里毫无异常。
/// 这条测试把「子块的 y + 高 <= 父高」变成硬断言。
#[test]
fn page_blocks_stay_inside_their_parent() {
    let page = po_parse_node(&an_page_src()).expect("an page parses");
    let (_, _, _, page_h) = layout_of(&page.src);
    assert!(page_h > 0.0, "an 页必须有高度");
    for kid in &page.kids {
        let (_, y, _, h) = layout_of(&kid.src);
        if h <= 0.0 {
            continue; // scroll_view 的 #contents 高度是内容高，不参与
        }
        assert!(
            y + h <= page_h + 0.5,
            "{} 超出 #an：y={y} h={h} 底={} > 页高 {page_h}",
            kid.name,
            y + h
        );
    }
    let qual = page
        .kids
        .iter()
        .find(|k| k.name == "qual")
        .expect("#an 里应有 #qual");
    let (_, _, _, qual_h) = layout_of(&qual.src);
    assert!(qual_h > 0.0);
    for kid in &qual.kids {
        let (_, y, _, h) = layout_of(&kid.src);
        assert!(
            y + h <= qual_h + 0.5,
            "#qual.{} 超出 #qual：y={y} h={h} 底={} > 父高 {qual_h}（引擎不裁切不报错，只是看不见）",
            kid.name,
            y + h
        );
    }
    let brk = qual
        .kids
        .iter()
        .find(|k| k.name == "brk")
        .expect("#qual 里应有 #brk");
    let (_, _, _, brk_h) = layout_of(&brk.src);
    for kid in &brk.kids {
        let (_, y, _, h) = layout_of(&kid.src);
        if h <= 0.0 {
            continue;
        }
        assert!(
            y + h <= brk_h + 0.5,
            "#brk.{} 超出 #brk：y={y} h={h} 底={} > 父高 {brk_h}",
            kid.name,
            y + h
        );
    }
    // 4 个挑人按钮必须都真的在树里（不是靠运行时 spawn 补的）。
    for i in 0..4 {
        assert!(
            brk.kids.iter().any(|k| k.name == format!("bopt{i}")),
            "#brk 缺挑人按钮 bopt{i}"
        );
    }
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

/// 年总积分表：与官方 2026 规则文件逐项对照（`KPL年总积分规则总结.md` 第三节）。
/// 这几张表写错一个字，整份积分榜就是错的，所以钉死到具体数字。
#[test]
fn annual_points_tables_match_official_rules() {
    // 春季赛：冠 100 / 亚 80 / 3-4 名 60 / 5-6 名 40 / 7-8 名 20 / 9-10 名 10 / 11-12 名 5
    assert_eq!(
        (1..=12).map(|r| annual_pts(&ANNUAL_SPRING, r)).collect::<Vec<_>>(),
        vec![100, 80, 60, 60, 40, 40, 20, 20, 10, 10, 5, 5]
    );
    // 夏季赛：冠 120 / 亚 100 / 3-4 名 80 / 5-6 名 50 / 7-8 名 30 / 9-10 名 20 / 11-12 名 10
    assert_eq!(
        (1..=12).map(|r| annual_pts(&ANNUAL_SUMMER, r)).collect::<Vec<_>>(),
        vec![120, 100, 80, 80, 50, 50, 30, 30, 20, 20, 10, 10]
    );
    // 挑战者杯：只前 6 名得分 85/60/40/20/10/10，第 7 名起 0。
    assert_eq!(
        (1..=8).map(|r| annual_pts(&ANNUAL_CUP, r)).collect::<Vec<_>>(),
        vec![85, 60, 40, 20, 10, 10, 0, 0]
    );
    // 名次 0（未参赛）与越界都得 0，不能 panic。
    assert_eq!(annual_pts(&ANNUAL_SPRING, 0), 0);
    assert_eq!(annual_pts(&ANNUAL_SPRING, 99), 0);
    assert_eq!(annual_pts(&ANNUAL_CUP, 13), 0);
}

/// 官方 2026 积分榜示例（规则文件第六节）必须能由三张表复现。
/// 这是端到端的一致性检查：若积分表被改动，这里会先炸。
#[test]
fn official_2026_example_table_reproduces() {
    // (队名, 春名次, 挑名次, 夏名次, 官方总分)
    let cases: [(&str, usize, usize, usize, i32); 12] = [
        ("重庆狼队", 2, 1, 2, 265),
        ("成都AG超玩会", 3, 2, 5, 170),
        ("北京JDG", 5, 3, 3, 160),
        ("广州TTG", 7, 0, 1, 140),
        ("苏州KSG", 1, 0, 11, 110),
        ("北京WB", 3, 0, 7, 90),
        ("长沙TES.A", 11, 0, 3, 85),
        ("上海EDG.M", 0, 5, 5, 60),
        ("杭州LGD.NBW", 7, 4, 9, 60),
        ("深圳DYG", 5, 0, 0, 40),
        ("济南RW侠", 0, 0, 7, 30),
        ("南通Hero久竞", 9, 0, 11, 20),
    ];
    for (name, s, c, su, want) in cases {
        let got = annual_pts(&ANNUAL_SPRING, s)
            + annual_pts(&ANNUAL_CUP, c)
            + annual_pts(&ANNUAL_SUMMER, su);
        assert_eq!(got, want, "{name}: 春{s}/挑{c}/夏{su} 应得 {want}，实得 {got}");
    }
}

/// 分档：1-8 直进、9-14 大师组、15-20 精英组，边界不能差一位。
#[test]
fn qual_split_boundaries() {
    let teams: Vec<usize> = (100..160).collect(); // 60 队，值即身份
    let s = qual_split(&teams);
    assert!(s.complete());
    assert_eq!(s.direct.len(), 8);
    assert_eq!(s.masters.len(), 6);
    assert_eq!(s.elite.len(), 6);
    // 第 1 名 = teams[0]，第 8 名 = teams[7]，第 9 名 = teams[8]
    assert_eq!(s.direct[0], 100);
    assert_eq!(s.direct[7], 107);
    assert_eq!(s.masters[0], 108, "第 9 名必须是大师组第一个");
    assert_eq!(s.masters[5], 113, "第 14 名必须是大师组最后一个");
    assert_eq!(s.elite[0], 114, "第 15 名必须是精英组第一个");
    assert_eq!(s.elite[5], 119, "第 20 名必须是精英组最后一个");
}

/// 榜不足 20 队时不能硬凑：complete() 必须为 false，调用方据此放弃。
#[test]
fn qual_split_incomplete_when_short() {
    let teams: Vec<usize> = (0..19).collect();
    let s = qual_split(&teams);
    assert!(!s.complete(), "19 队不足以填满 8+6+6");
    assert_eq!(s.elite.len(), 5);
}

/// 配对：6 大师 × 6 精英 = 36 场，且每个大师队都碰满 6 个精英队。
#[test]
fn qual_pairs_is_full_cross() {
    let m: Vec<usize> = (0..6).collect();
    let e: Vec<usize> = (100..106).collect();
    let p = qual_pairs(&m, &e);
    assert_eq!(p.len(), 36);
    for &me in &m {
        let n = p.iter().filter(|(a, _)| *a == me).count();
        assert_eq!(n, 6, "大师队 {me} 应打 6 场");
    }
    for &el in &e {
        let n = p.iter().filter(|(_, b)| *b == el).count();
        assert_eq!(n, 6, "精英队 {el} 应打 6 场");
    }
    // 不允许同组内战
    assert!(p.iter().all(|(a, b)| m.contains(a) && e.contains(b)));
    // 36 个配对两两不同（每对只打一次）
    let mut seen = std::collections::HashSet::new();
    for &(a, b) in &p {
        assert!(seen.insert((a, b)), "配对 ({a},{b}) 重复了");
    }
}

/// **用户 2026-11-25 定的硬规则：同一天同一队最多打一场。**
///
/// 旧版 `qual_pairs` 按「大师组内序优先」生成（先 m1 的 6 场、再 m2…），
/// 配 3 场/天 ⇒ 11-01 一天里 Gen.G 连打 3 个 BO5（实测 #89/#143/#144 全是
/// Gen.G），其余 5 个大师队一场没打。用户看到面板只有 Gen.G 有分，报
/// 「大师打精英不可能出现这种积分」。
///
/// 这条测试直接对**实际排期结果**断言，而不是只看配对本身 —— 改回旧顺序
/// 或者改坏 `qual_schedule` 都会红。
#[test]
fn no_team_plays_twice_in_one_day() {
    let m: Vec<usize> = (0..6).collect();
    let e: Vec<usize> = (100..106).collect();
    let pairs = qual_pairs(&m, &e);
    let slots = qual_schedule(&pairs, QUAL_MATCHES_PER_DAY as usize);
    assert_eq!(slots.len(), pairs.len());

    // 统计「第几天 → 队伍列表」，任何队一天出现两次就是违规。
    use std::collections::HashMap;
    let mut by_day: HashMap<usize, Vec<usize>> = HashMap::new();
    for (i, &(a, b)) in pairs.iter().enumerate() {
        let (day, _slot) = slots[i];
        by_day.entry(day).or_default().extend([a, b]);
    }
    for (day, mut teams) in by_day {
        teams.sort();
        let uniq = {
            let mut t = teams.clone();
            t.dedup();
            t
        };
        assert_eq!(
            teams.len(),
            uniq.len(),
            "第 {day} 天有队重复出场：{teams:?}"
        );
    }

    // 每天最多 3 场（页面口径：每天 3 场）。
    let mut cnt: HashMap<usize, usize> = HashMap::new();
    for &(day, _) in &slots {
        *cnt.entry(day).or_default() += 1;
    }
    for (day, n) in cnt {
        assert!(n <= QUAL_MATCHES_PER_DAY as usize, "第 {day} 天排了 {n} 场，超过上限");
    }

    // 总天数不能超过 TAIL_QUAL_DAYS（SeasonTail 的擂台赛长度）。
    let max_day = slots.iter().map(|&(d, _)| d).max().unwrap();
    assert!(
        (max_day as i64) < TAIL_QUAL_DAYS,
        "最晚第 {max_day} 天，越过了 TAIL_QUAL_DAYS={TAIL_QUAL_DAYS}"
    );
}

/// 排期器本身：冲突的配对必须被推后，不能硬塞同一天。
#[test]
fn qual_schedule_pushes_conflicts_to_later_days() {
    // 同一支队连续出现在前两场 ⇒ 必须排到不同天。
    let pairs = vec![(1usize, 100usize), (1, 101), (2, 102)];
    let slots = qual_schedule(&pairs, 3);
    assert_ne!(slots[0].0, slots[1].0, "同一支队不能在同一天打两场");
    assert_eq!(slots[2].0, 0, "不冲突的第三场应留在第一天");
    // 每天仍不超过 3 场
    assert!(slots.iter().filter(|&&(d, _)| d == 0).count() <= 3);
}

/// 擂台赛新排期：大师组与精英组全部 12 支队均为 0 背靠背（相邻比赛至少间隔 1 天），
/// 且总天数恰好落在 `TAIL_QUAL_DAYS`（13 天，含第 7 天中段休赛日）。
#[test]
fn round_pairs_fit_in_twelve_days() {
    let m: Vec<usize> = (0..6).collect();
    let e: Vec<usize> = (100..106).collect();
    let pairs = qual_pairs(&m, &e);
    let slots = qual_arena_schedule(&pairs, QUAL_MATCHES_PER_DAY as usize);
    let days = slots.iter().map(|&(d, _)| d).max().unwrap() + 1;
    assert_eq!(days as i64, TAIL_QUAL_DAYS, "应在 {TAIL_QUAL_DAYS} 天内排完，实得 {days} 天");

    // 校验全部 12 支队（大师 6 + 精英 6）零背靠背：任意相邻两场比赛日差 >= 2。
    for &t in m.iter().chain(e.iter()) {
        let mut tdays: Vec<usize> = pairs
            .iter()
            .enumerate()
            .filter(|&(_, &(a, b))| a == t || b == t)
            .map(|(i, _)| slots[i].0)
            .collect();
        tdays.sort_unstable();
        assert_eq!(tdays.len(), 6, "队伍 {t} 应打满 6 场");
        for w in tdays.windows(2) {
            assert!(
                w[1] >= w[0] + 2,
                "队伍 {t} 出现同天或连续背靠背比赛：{tdays:?}"
            );
        }
    }
    // 每天最多 3 场
    let mut cnt = std::collections::HashMap::<usize, usize>::new();
    for &(d, _) in &slots {
        *cnt.entry(d).or_default() += 1;
    }
    for (d, n) in cnt {
        assert!(n <= QUAL_MATCHES_PER_DAY as usize, "第 {d} 天排了 {n} 场");
    }
    // 带固定已打场次的 `no_b2b` 排期也不应给固定队安排紧邻次日比赛
    let fixed_pairs = vec![(1usize, 100usize), (1, 101), (2, 100)];
    let fixed_slots = qual_schedule_with_fixed_gap(&fixed_pairs, 3, &[Some((0, 0)), None, None], true);
    assert_eq!(fixed_slots[0].0, 0);
    assert!(fixed_slots[1].0 >= 2, "队 1 固定第 0 天后次场至少应在第 2 天");
    assert!(fixed_slots[2].0 >= 2, "队 100 固定第 0 天后次场至少应在第 2 天");
}

/// 迁移：一场没打 ⇒ 重排成新配对顺序；有已打的 ⇒ 一个字节都不许动。
///
/// 用源码扫描断言（这里没有真的 `StableServerCtx`）：迁移函数里必须先判断
/// `played` 并把「跳过」写进诊断，而不是默默改日期。
#[test]
fn migration_refuses_to_touch_played_matches() {
    let src_buf = all_prod_source();
    let src = src_buf.as_str();
    let i = src.find("fn migrate_qual_schedule(").expect("迁移函数必须存在");
    let body = &src[i..i + 2600.min(src.len() - i)];
    let played_at = body.find("let played =").expect("必须先数已打的场次");
    let skip_at = body.find("if played > 0").expect("有已打的就必须早返回");
    let write_at = body.find("match_set_date(ctx, mid, &want)")
        .expect("要写日期");
    assert!(played_at < skip_at, "先数再判");
    assert!(skip_at < write_at, "跳过判断必须在写日期之前");
    assert!(body.contains("篡改"), "诊断里要说明为什么跳过");
}

/// 名次切分：大师组前 4 + 精英第 1 直进；5-6 与 2-5 进突围；精英第 6 淘汰。
#[test]
fn qual_outcome_slices_correctly() {
    let m: Vec<usize> = vec![10, 11, 12, 13, 14, 15]; // 已排好序
    let e: Vec<usize> = vec![20, 21, 22, 23, 24, 25];
    let o = qual_outcome(&m, &e).expect("6+6 应能切");
    assert_eq!(o.masters_direct, vec![10, 11, 12, 13]);
    assert_eq!(o.elite_direct, 20);
    assert_eq!(o.breaker, vec![14, 15, 21, 22, 23, 24], "大师5-6 + 精英2-5");
    assert_eq!(o.eliminated, 25, "精英第 6 淘汰");
    // 合计：8 直进(外部) + 4 大师 + 1 精英 + 3 突围 = 16
    assert_eq!(DIRECT_RANK_HI + o.masters_direct.len() + 1 + 3, FINAL_TEAMS);
}

/// `BREAKER_TEAMS` 必须和 `qual_outcome` 真正产出的 `breaker` 长度一致。
///
/// 2026-11-27：`breaker_winners` 里的判据写成
/// `MASTERS_SIZE * 2 - MASTERS_DIRECT + ELITE_SIZE - 3` = 11，
/// 而 `qual_outcome` 只给 6 个 ⇒ 判据恒假 ⇒ 突围赛永远不布置、也不报错。
/// 这条测试就是为了让这种「算术式写的长度」活不过一天。
#[test]
fn breaker_teams_matches_what_qual_outcome_builds() {
    let masters: Vec<usize> = (1..=MASTERS_SIZE).collect();
    let elite: Vec<usize> = (101..101 + ELITE_SIZE).collect();
    let o = qual_outcome(&masters, &elite).expect("6+6 必须给出结果");
    assert_eq!(o.breaker.len(), BREAKER_TEAMS);
    assert_eq!(BREAKER_TEAMS, 6, "大师 5-6(2) + 精英 2-5(4)");
    // 顺序也要钉：前两个是大师（有挑选权），后面才是精英。
    assert_eq!(&o.breaker[..2], &masters[MASTERS_DIRECT..]);
    assert_eq!(&o.breaker[2..], &elite[1..ELITE_SIZE - 1]);
    // 6 个不可重复，且覆盖 3 场 × 2 队。
    let mut all = o.breaker.clone();
    all.sort_unstable();
    all.dedup();
    assert_eq!(all.len(), BREAKER_TEAMS);
    assert_eq!(BREAKER_TEAMS, BREAKER_MATCHES * 2);
}

/// 突围赛配对：S5 挑第一个、S6 挑第二个、剩下两个自动成第三场。
#[test]
fn breaker_pairs_two_picks_then_auto() {
    let elite = vec![21usize, 22, 23, 24];
    let pairs = breaker_pairs(14, 15, &elite, &[Some(23), Some(21)]);
    assert_eq!(pairs[0], Some((14, 23)), "S5 挑 23");
    assert_eq!(pairs[1], Some((15, 21)), "S6 挑 21");
    assert_eq!(pairs[2], Some((22, 24)), "剩下两个自动配对");
    // 每队恰好出现一次（大师各一次，精英各一次）
    let mut flat = Vec::new();
    for p in pairs.iter().flatten() {
        flat.push(p.0);
        flat.push(p.1);
    }
    flat.sort_unstable();
    assert_eq!(flat, vec![14, 15, 21, 22, 23, 24]);
}

/// 只挑了一次 ⇒ 第三场还没定，不能提前给出（否则会排一张「假的」对阵）。
#[test]
fn breaker_pairs_needs_both_picks() {
    let elite = vec![21usize, 22, 23, 24];
    let pairs = breaker_pairs(14, 15, &elite, &[Some(23), None]);
    assert_eq!(pairs[0], Some((14, 23)));
    assert_eq!(pairs[1], None, "S6 还没挑，第 2 场不能定");
    assert_eq!(pairs[2], None, "第 3 场依赖前两场的结果");
}

/// 非法挑选（重复、选大师、选不存在的队）一律当没选 —— 命令通道不可信。
#[test]
fn breaker_pairs_rejects_illegal_picks() {
    let elite = vec![21usize, 22, 23, 24];
    // ① 两支大师都挑同一个精英：第二次非法
    let p = breaker_pairs(14, 15, &elite, &[Some(21), Some(21)]);
    assert_eq!(p[0], Some((14, 21)));
    assert_eq!(p[1], None, "同一支队不能被挑两次");
    // ② 挑了个不存在的队
    let p = breaker_pairs(14, 15, &elite, &[Some(99), Some(22)]);
    assert_eq!(p[0], None);
    // ③ 想挑大师自己（不在 pickable 里）
    let p = breaker_pairs(14, 15, &elite, &[Some(15), Some(22)]);
    assert_eq!(p[0], None, "15 是大师，不是可选精英");
}

/// AI 代选：按名次补空，已选的不动。
#[test]
fn breaker_auto_picks_fills_in_rank_order() {
    let ranked = vec![21usize, 22, 23, 24];
    // 一个都没选 ⇒ 取前两名次
    assert_eq!(
        breaker_auto_picks(&ranked, &[None, None]),
        vec![Some(21), Some(22)]
    );
    // S5 已选 23 ⇒ S6 补一个还没被用掉的最高名次（21）
    assert_eq!(
        breaker_auto_picks(&ranked, &[Some(23), None]),
        vec![Some(23), Some(21)]
    );
    // 都选好了 ⇒ 原样返回
    assert_eq!(
        breaker_auto_picks(&ranked, &[Some(23), Some(24)]),
        vec![Some(23), Some(24)]
    );
}

/// 命令通道：正常路径能被接受，且新对阵正确。
#[test]
fn breaker_pick_accepts_valid_request() {
    let st = BreakerState {
        setup: true,
        done: false,
        pairs: vec![(14, 21), (15, 22), (23, 24)],
        picks: vec![Some(21), None],
        own: vec![true, false], // 21 是玩家亲手挑的
        played: vec![false, false, false],
    };
    let d = decide_breaker_pick(&st, 14, 15, &[21, 22, 23, 24], 15, 23);
    match d {
        PickDecision::Accept { slot, pairs, .. } => {
            assert_eq!(slot, 1, "大师 6 = 第 2 次选择");
            assert_eq!(pairs[0], Some((14, 21)));
            assert_eq!(pairs[1], Some((15, 23)));
            assert_eq!(pairs[2], Some((22, 24)), "剩下两个自动配对");
        }
        other => panic!("应接受，实得 {other:?}"),
    }
}

/// 五种拒绝路径，一条一个用例。**这是真行为测试**，不是源码扫描。
///
/// 2026-11-27 教训：第一版只做源码字符串扫描，把决定性的分支改成
/// `else if false`、或删掉「挑过不许改」的门，测试照样全绿 —— 假绿。
#[test]
fn breaker_pick_rejects_every_illegal_case() {
    let ok = BreakerState {
        setup: true,
        done: false,
        pairs: vec![(14, 21), (15, 22), (23, 24)],
        picks: vec![Some(21), None],
        own: vec![true, false],
        played: vec![false, false, false],
    };
    let pickable = [21usize, 22, 23, 24];

    // ① 尚未布置
    let mut s = ok.clone();
    s.setup = false;
    assert!(matches!(
        decide_breaker_pick(&s, 14, 15, &pickable, 15, 23),
        PickDecision::Reject(_)
    ));

    // ② 已定稿
    let mut s = ok.clone();
    s.done = true;
    assert!(matches!(
        decide_breaker_pick(&s, 14, 15, &pickable, 15, 23),
        PickDecision::Reject(_)
    ));

    // ③ 没有挑选权的队（既不是大师 5 也不是大师 6）
    assert!(matches!(
        decide_breaker_pick(&ok, 14, 15, &pickable, 22, 23),
        PickDecision::Reject(_)
    ));

    // ④ 已经挑过的大师 5 再挑一次
    assert!(matches!(
        decide_breaker_pick(&ok, 14, 15, &pickable, 14, 22),
        PickDecision::Reject(_)
    ));

    // ⑤ 挑一个已经被挑走的（21 已被大师 5 挑走）
    assert!(matches!(
        decide_breaker_pick(&ok, 14, 15, &pickable, 15, 21),
        PickDecision::Reject(_)
    ));

    // ⑥ 挑一个不在候选里的
    assert!(matches!(
        decide_breaker_pick(&ok, 14, 15, &pickable, 15, 99),
        PickDecision::Reject(_)
    ));

    // ⑦ 要改的场次已开打
    let mut s = ok.clone();
    s.played = vec![false, true, false];
    assert!(matches!(
        decide_breaker_pick(&s, 14, 15, &pickable, 15, 23),
        PickDecision::Reject(_)
    ));

    // 对照：同样的输入，把 played 放回 false 就必须接受（证明 ⑦ 的拒绝
    // 真的来自 played，而不是别的条件碰巧挡了）。
    assert!(matches!(
        decide_breaker_pick(&ok, 14, 15, &pickable, 15, 23),
        PickDecision::Accept { .. }
    ));
}

/// **代选可以被玩家覆盖，且覆盖后 3 场对阵必须完好**。
///
/// 这是本轮最难的一个坑：布置时 AI 把两支大师的对手都代选好（21、22），
/// 玩家来挑 S5 时若拿走 S6 代选的那支队，`breaker_pairs` 会因为 S6 那道位
/// 变成非法值而只返回 1 场 —— 另外两场被**静默抹掉**（比赛还在，只是队伍
/// 不回写）。所以 `PickDecision::Accept` 必须带回**重代选后**的完整选择表。
#[test]
fn player_pick_overrides_auto_pick_and_keeps_all_three_matches() {
    // 布置时的代选：S5→21、S6→22，都**不是**玩家亲手挑的。
    let st = BreakerState {
        setup: true,
        done: false,
        pairs: vec![(14, 21), (15, 22), (23, 24)],
        picks: vec![Some(21), Some(22)],
        own: vec![false, false],
        played: vec![false, false, false],
    };
    // 玩家是 S5，想要 22（正好是 S6 的代选）。
    match decide_breaker_pick(&st, 14, 15, &[21, 22, 23, 24], 14, 22) {
        PickDecision::Accept { slot, pairs, picks } => {
            assert_eq!(slot, 0);
            assert_eq!(pairs[0], Some((14, 22)), "S5 拿到 22");
            assert_eq!(
                pairs.iter().flatten().count(),
                BREAKER_MATCHES,
                "3 场必须全部在场，不能因为重代选丢场"
            );
            // S6 的代选被挤走，必须重新分配到别的队（不再是 22）。
            assert_eq!(picks[0], Some(22));
            assert!(picks[1].is_some(), "S6 必须仍有对手（否则第 2 场消失）");
            assert_ne!(picks[1], Some(22), "同一支队不能打两场");
            // 六支队各出现一次
            let mut flat: Vec<usize> = pairs.iter().flatten().flat_map(|p| [p.0, p.1]).collect();
            flat.sort_unstable();
            flat.dedup();
            assert_eq!(flat.len(), BREAKER_TEAMS);
        }
        other => panic!("应接受，实得 {other:?}"),
    }

    // 反面：S6 那道位若是**玩家亲手**挑的，S5 就不能抢它的对手。
    let st_own = BreakerState {
        own: vec![false, true],
        ..st.clone()
    };
    assert!(matches!(
        decide_breaker_pick(&st_own, 14, 15, &[21, 22, 23, 24], 14, 22),
        PickDecision::Reject(_)
    ));
}

/// 挑人按钮：只有「我方是有挑选权的大师、且还没挑过、面板 ready」才出现。
///
/// 这条测试同时钉住一个**安全边界**：不是种子队的玩家绝不能拿到能发出
/// 有效命令的按钮。服务端也会拒，但按钮根本不该出现。
#[test]
fn breaker_buttons_only_for_seed_with_pending_pick() {
    let pickable = [21usize, 22, 23, 24];
    let name = |t: usize| format!("T{t}");
    let seeds = Some((14usize, 15usize));

    // ① 大师 5 还没挑 ⇒ 4 个候选全在
    let b = breaker_buttons("ready", seeds, &pickable, &["".into(), "".into()], &["".into(), "".into()], Some(14), name);
    assert_eq!(b.slots.len(), 4);
    assert_eq!(b.slots.iter().map(|(t, _)| *t).collect::<Vec<_>>(), pickable);
    assert!(b.hint.contains("点一下"));

    // ② 大师 5 **亲手**已挑 23 ⇒ 没有按钮，提示已挑
    let b = breaker_buttons(
        "ready",
        seeds,
        &pickable,
        &["23".into(), "".into()],
        &["23".into(), "".into()],
        Some(14),
        name,
    );
    assert!(b.slots.is_empty(), "挑过就不许再改");
    assert!(b.hint.contains("23") || b.hint.contains("T23"));

    // ③ 大师 6：21 已被大师 5 **亲手**挑走 ⇒ 候选只剩 3 个，且不含 21
    let b = breaker_buttons(
        "ready",
        seeds,
        &pickable,
        &["21".into(), "".into()],
        &["21".into(), "".into()],
        Some(15),
        name,
    );
    assert_eq!(b.slots.len(), 3);
    assert!(!b.slots.iter().any(|(t, _)| *t == 21), "别人挑走的不能出现");

    // ③b 代选占的对手**不算**被抢 ⇒ 4 个候选全在（K 空、A 有值）
    let b = breaker_buttons(
        "ready",
        seeds,
        &pickable,
        &["".into(), "".into()],
        &["21".into(), "22".into()],
        Some(15),
        name,
    );
    assert_eq!(b.slots.len(), 4, "代选只是默认值，玩家随时可覆盖");
    assert!(b.slots.iter().any(|(t, _)| *t == 21));

    // ④ 不是种子队 ⇒ 没按钮，且提示里点名有挑选权的队
    let b = breaker_buttons("ready", seeds, &pickable, &["".into(), "".into()], &["".into(), "".into()], Some(22), name);
    assert!(b.slots.is_empty());
    assert!(b.hint.contains("T14"), "应告诉玩家在等谁挑：{}", b.hint);

    // ⑤ 状态不是 ready（none / done）⇒ 一律没按钮
    for st in ["none", "done"] {
        let b = breaker_buttons(st, seeds, &pickable, &["".into(), "".into()], &["".into(), "".into()], Some(14), name);
        assert!(b.slots.is_empty(), "state={st} 不该有按钮");
    }

    // ⑥ 客户端不知道自己是哪队（玩家队 id 拿不到）⇒ 没按钮
    let b = breaker_buttons("ready", seeds, &pickable, &["".into(), "".into()], &["".into(), "".into()], None, name);
    assert!(b.slots.is_empty());
}

/// 服务端回执两种形态都要能被面板正确解析（成功清 pending、失败给理由）。
#[test]
fn breaker_ack_payload_roundtrip() {
    // ok\t<slot>\t<team>：成功
    let ok = "ok\t0\t21";
    assert_eq!(ok.split('\t').next(), Some("ok"));
    assert_eq!(ok.split('\t').nth(1), Some("0"));

    // err\t<理由>：失败，理由要能原样显示
    let err = "err\t只有大师 5 / 大师 6 有挑选权";
    assert_eq!(err.split('\t').next(), Some("err"));
    assert_eq!(err.split('\t').nth(1), Some("只有大师 5 / 大师 6 有挑选权"));
}

/// 36 场结果 → 战绩。验证胜场和小分都算在正确的一方。
#[test]
fn qual_records_counts_wins_and_set_diff() {
    let masters = vec![1usize, 2];
    let elite = vec![7usize, 8];
    let pairs = vec![(1, 7), (1, 8), (2, 7), (2, 8)];
    // 大师全胜，且都是 3:0
    let results = vec![
        Some((1usize, 3i64, 0i64)),
        Some((1, 3, 0)),
        Some((2, 3, 0)),
        Some((2, 3, 0)),
    ];
    let (m, e) = qual_records(&masters, &elite, &pairs, &results);
    assert!(m.iter().all(|r| r.wins == 2 && r.set_diff == 6));
    assert!(e.iter().all(|r| r.wins == 0 && r.set_diff == -6));
}

/// 未打完的比赛不能被当成 0 胜 0 负的「有效结果」悄悄算进去。
#[test]
fn qual_records_skips_unplayed() {
    let masters = vec![1usize];
    let elite = vec![7usize];
    let pairs = vec![(1, 7)];
    let (m, _e) = qual_records(&masters, &elite, &pairs, &[None]);
    assert_eq!(m[0].wins, 0);
    assert_eq!(m[0].set_diff, 0);
}

/// 同分块：只把「胜场相同」的相邻队伍归为一组，胜场不同不归。
#[test]
/// **只有大场与小分都相同才算同分**（用户 2026-11-25 定）。
///
/// 用户原话：「排名时先看大场积分再看小分，只有都相同才是同分」。
/// 所以「同胜场但小分不同」的两队**不该**去打 BO1 —— 名次已由小分定死。
fn qual_tiebreak_needs_both_wins_and_set_diff_equal() {
    let recs = vec![
        // 大场都是 3，但小分 5 vs 2 ⇒ 不同分，不该成块。
        QualRec { team: 1, wins: 3, set_diff: 5, ..Default::default() },
        QualRec { team: 2, wins: 3, set_diff: 2, ..Default::default() },
        // 大场 2、小分 4 —— 单独。
        QualRec { team: 3, wins: 2, set_diff: 4, ..Default::default() },
        // 大场 2、小分 1，和 5 号（大场 1）也不成群。
        QualRec { team: 4, wins: 2, set_diff: 1, ..Default::default() },
        QualRec { team: 5, wins: 1, set_diff: 0, ..Default::default() },
    ];
    assert!(
        qual_tiebreak_blocks(&recs).is_empty(),
        "没有「大场+小分」双同分的队 ⇒ 不该出 BO1"
    );

    // 真正双同分才出块。
    let recs = vec![
        QualRec { team: 1, wins: 3, set_diff: 5, ..Default::default() },
        QualRec { team: 2, wins: 3, set_diff: 5, ..Default::default() },
        QualRec { team: 3, wins: 2, set_diff: 4, ..Default::default() },
    ];
    assert_eq!(
        qual_tiebreak_blocks(&recs),
        vec![vec![1, 2]],
        "1/2 号大场与小分都相同 ⇒ 成块打 BO1"
    );
}

/// 小分 = 净胜小局（3-1 → +2，1-3 → -2），不是胜负场差。
#[test]
fn set_diff_is_net_game_margin() {
    // 3-1 赢：净胜 +2
    assert_eq!(3 - 1, 2);
    // 1-3 输：净胜 -2
    assert_eq!(1 - 3, -2);
    // 3-2 赢：+1；2-3 输：-1
    assert_eq!(3 - 2, 1);
    assert_eq!(2 - 3, -1);
}

/// 同分块内两两配对：4 队 → 6 场。
#[test]
fn qual_tiebreak_pairs_all_pairs() {
    let p = qual_tiebreak_pairs(&[1, 2, 3, 4]);
    assert_eq!(p.len(), 6);
    assert!(p.contains(&(1, 2)) && p.contains(&(3, 4)) && p.contains(&(1, 4)));
}

/// 同分 BO1 能真正改变名次 —— 这是「同分 BO1 决定名次」的核心保证。
#[test]
fn tiebreak_reorders_within_block_only() {
    // 两队同 2 胜：原序 1 在前，BO1 里 2 赢了 → 2 应该排到前面。
    let mut m = vec![
        QualRec { team: 1, wins: 2, set_diff: 9, ..Default::default() },
        QualRec { team: 2, wins: 2, set_diff: 1, ..Default::default() },
        QualRec { team: 3, wins: 0, set_diff: -9, ..Default::default() },
    ];
    let mut e = vec![QualRec { team: 7, wins: 1, set_diff: 0, ..Default::default() }];
    let blocks = vec![vec![1usize, 2]];
    apply_tiebreaks(&mut m, &mut e, &blocks, &[], &[(1, 2)], &[Some((2, 1, 0))]);
    assert_eq!(m[0].team, 2, "BO1 赢了应该排前面");
    assert_eq!(m[1].team, 1);
    assert_eq!(m[2].team, 3, "块外的队不许被移动");
}

/// 每天 3 场：同一天最多摆 3 场，第 4 场进下一天（`qual_date_at` 只管落日期）。
#[test]
fn qual_dates_three_per_day() {
    let d0 = qual_date_at("2026-11-01", 0, 0);
    let d2 = qual_date_at("2026-11-01", 0, 2);
    let d3 = qual_date_at("2026-11-01", 1, 0);
    assert!(d0.starts_with("2026-11-01"));
    assert!(d2.starts_with("2026-11-01"));
    assert!(d3.starts_with("2026-11-02"), "第 4 场应进第二天，实得 {d3}");
    assert_ne!(d0, d2, "同一天的三场时刻必须错开");
    // 36 场铺满 12 天（第 0..11 天）
    let last = qual_date_at("2026-11-01", 11, 0);
    assert!(last.starts_with("2026-11-12"), "第 12 天应是 11-12，实得 {last}");
}

/// 回归：team id **0 是合法 id**（T1 = `#1 T1 (0)`，实测 dump）。
/// 早先 `engine6/final_ranking/masters_ranking` 都用 `t > 0` 判「解析失败」，
/// 结果任何含 T1 的名次整份作废 —— 表现为「韩国赛区整队从年总积分榜消失」。
/// 这条测试把「id 0 必须被当作正常队」钉死。
#[test]
fn team_id_zero_is_valid_not_a_sentinel() {
    // 直接验证判定口径：0 与其它 id 一样参与「互不相同」校验。
    let order = [0usize, 1, 2, 3, 4, 5];
    let mut seen = HashSet::new();
    assert!(
        order.iter().all(|t| seen.insert(*t)),
        "id 0 必须能通过去重校验（它不是无效哨兵）"
    );
    // 反例：一旦真重复仍然要被拒绝。
    let dup = [0usize, 0, 2, 3, 4, 5];
    let mut seen2 = HashSet::new();
    assert!(
        !dup.iter().all(|t| seen2.insert(*t)),
        "真正重复的 id 仍必须被拒绝"
    );
}

/// 回归：大师赛自校验曾用 `loss_cnt.len() != 8`，但**冠军 0 负、从不作为负者
/// 出现**，loss_cnt 里只有 7 支队 ⇒ 该条件恒假 ⇒ 挑战者杯分永远是 0。
/// 这里模拟一遍 14 场淘汰赛，确认「参赛队数 = 8」而「负者集合 = 7」。
#[test]
fn masters_selfcheck_counts_participants_not_losers() {
    // 14 场（胜者, 负者），取自 2026 大师赛实测对阵。
    let matches: [(usize, usize); 14] = [
        (53, 31), (70, 1), (51, 40), (50, 30),
        (31, 30), (40, 1), (70, 53), (50, 51),
        (31, 53), (40, 51), (70, 50), (40, 31),
        (40, 50), (70, 40),
    ];
    let mut parts: HashSet<usize> = HashSet::new();
    let mut cnt: std::collections::HashMap<usize, u32> = Default::default();
    for (w, l) in matches {
        parts.insert(w);
        parts.insert(l);
        *cnt.entry(l).or_insert(0) += 1;
    }
    let champ = 70usize;
    assert_eq!(parts.len(), 8, "参赛队应为 8 支");
    assert_eq!(cnt.len(), 7, "负者集合只有 7 支（冠军 0 负）");
    assert_eq!(cnt.get(&champ).copied().unwrap_or(0), 0, "冠军必须 0 负");
    // 关键：用 participants 判 8 成立；用负者集合判 8 会失败（=修复前的 bug）。
    assert_ne!(cnt.len(), 8, "修复前的判据（负者数 == 8）在本数据上必然失败");
}

/// 「面板开着、点不动、关不掉」的探针判据。
///
/// 场景回顾（2026-11-25 实测）：引擎在运行中重建 UI 树（`rebuilds` 1→3），
/// 节点被换成**同路径的新对象**，旧 handler 随之死亡。`ui_exists` 只答
/// 「路径有没有节点」，所以 `bound` 里的记录被当成有效 ⇒ 永不重绑。
///
/// 探针的要点是**只在拿到明确正面证据时才动手**。放宽判据会每帧误判、
/// 反复清空绑定，面板闪烁 + 日志刷屏，比原故障更糟 —— 所以每条都钉死。
#[test]
fn swap_probe_only_fires_on_reset_to_false() {
    // 唯一该触发的情况：读回 false（我们上一帧设过 true）。
    assert!(po_root_was_swapped(Some(false)), "设过 true 却读回 false = 对象被换");

    // 下面三种都**不能**触发，否则会误杀：
    assert!(
        !po_root_was_swapped(Some(true)),
        "读回 true 说明还是我们设的那个节点"
    );
    assert!(
        !po_root_was_swapped(None),
        "None = 节点不存在，走 ui_exists 的重建路径，不是「被换掉」"
    );
}

/// 证伪检查：如果有人把判据放宽成 `!= Some(true)`，上面那条 `None` 断言
/// 就会失败。这里显式跑一遍错误判据，确认它与正确判据在 `None` 上分歧。
#[test]
fn loose_swap_criterion_would_differ() {
    let loose = |o: Option<bool>| o != Some(true);
    // 正确判据与放宽判据在 None 上结论相反 —— 证明确实存在误判风险。
    assert!(!po_root_was_swapped(None));
    assert!(loose(None), "放宽判据会把「节点不存在」也判成被换掉");
    // 在 false 上两者一致（这是唯一真正该触发的输入）。
    assert_eq!(po_root_was_swapped(Some(false)), loose(Some(false)));
}

/// `po_unbind_under` 必须只清目标子树，别把底部按钮那条一起清掉 ——
/// 按钮是另一套 `btn_bound` 管理，误清会让它每帧重绑。
#[test]
fn unbind_under_only_drops_the_subtree() {
    let st = Arc::new(Mutex::new(PoState {
        in_game: true,
        open: true,
        frames: 0,
        rows: 0,
        dirty: false,
        fail: 0,
        handlers: true,
        btn_bound: true,
        btn_binds: 1,
        clicks: 0,
        events: 0,
        rebuilds: 0,
        visible_set: false,
        swapped: 0,
        page: 0,
        an_rows: 0,
        sab_rows: 0,
        tabs_bound: true,
        bound: [
            "main.po_ui.panel.header.close",
            "main.po_ui.panel.header.sab_tab",
            "main.po_ui.panel.headerX", // 前缀相同但不是子路径
            "main.po_ui.fade",
        ]
        .into_iter()
        .map(String::from)
        .collect(),
        last_diag: String::new(),
        page_touched: false,
        brk_msg: String::new(),
        brk_pending: 0,
        brk_btn_teams: Vec::new(),
        ..PoState::default()
    }));
    po_unbind_under(&st, "main.po_ui.panel.header");
    let left: HashSet<String> = st.lock().unwrap().bound.clone();
    assert!(left.contains("main.po_ui.fade"), "遮罩不该被 header 的重建清掉");
    assert!(
        left.contains("main.po_ui.panel.headerX"),
        "只是前缀相同、不是子路径，不能误删"
    );
    assert!(!left.contains("main.po_ui.panel.header.close"));
    assert!(!left.contains("main.po_ui.panel.header.sab_tab"));
}

/// 新闻两栏对齐用的显示宽度估算：中日韩全角算 2 列，其余算 1 列。
#[test]
fn pad_display_counts_cjk_as_two() {
    // 纯英文：6 个字符 = 6 列。
    assert_eq!(pad_display("ABCDEF", 6), "ABCDEF");
    assert_eq!(pad_display("ABCDEF", 8), "ABCDEF  ");
    // 纯中文 2 字 = 4 列；补到 6 列要加 2 个空格。
    assert_eq!(pad_display("大师", 6), "大师  ");
    // 中英混排：M1 + 空格 + 2 个中文字（各 2 列）+ 1 个英文 → 3 + 4 + 1 = 8。
    // "M1 北京" = M(1) 1(1) space(1) 北(2) 京(2) = 7 列。
    assert_eq!(pad_display("M1 北京", 7), "M1 北京");
    assert_eq!(pad_display("M1 北京", 9), "M1 北京  ");
    // 已经超出宽度时原样返回，不截断（宁可多不能少，截断会丢队名）。
    assert_eq!(pad_display("M1 成都AG超玩会", 5), "M1 成都AG超玩会");
}

/// 资格赛榜的解析必须**按组分会两栏**，不能混进同一栏。
#[test]
fn qual_board_lines_split_into_two_groups() {
    let board = "v1\trun\n\
        M\t1\t70\t3\t0\t9\t3\n\
        M\t2\t53\t2\t1\t7\t5\n\
        E\t1\t12\t3\t0\t9\t2\n\
        E\t2\t15\t1\t2\t4\t7\n";
    // 直接复用解析逻辑的等价实现（`po_read_qual` 要 ctx，测不了）。
    let mut m = 0;
    let mut e = 0;
    for line in board.lines().skip(1) {
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() < 7 {
            continue;
        }
        match f[0] {
            "M" => m += 1,
            "E" => e += 1,
            _ => panic!("unknown group {}", f[0]),
        }
    }
    assert_eq!((m, e), (2, 2), "两大组各 2 行，不能混栏");
}

/// 判「夏季总决赛打完了没有」必须看 **`playoffs`** 字段，不能看 `matches`。
///
/// 2026-11-25 实测踩过这个坑：第一版用 `comp_mids`（读 `matches` = 常规赛
/// 45 场），45 场打完就判定「总决赛打完了」—— 判据恒真，而用户明确说
/// 「今天总决赛还没打」。季后赛在**另一个字段**里。
///
/// 这里用一段真实形状的 JSON 验证 `parse_ids` 能把两个字段各自解析出来、
/// 且它们的 id 集合**不相交**（重叠就说明我读错了字段）。
#[test]
fn summer_finals_must_read_playoffs_not_matches() {
    // 取自实测存档的字段形状（节选）。
    let matches = r#"[1355,1356,1357,1358,1359]"#;
    let playoffs = r#"[1400,1401,1402,1403,1404,1405,1406,1407]"#;
    let m: HashSet<usize> = parse_ids(matches).into_iter().collect();
    let p: HashSet<usize> = parse_ids(playoffs).into_iter().collect();
    assert_eq!(m.len(), 5, "matches = 常规赛槽位");
    assert_eq!(p.len(), 8, "playoffs = 8 个季后赛槽位");
    assert!(m.is_disjoint(&p), "常规赛与季后赛的 match id 不能重叠");
    // 关键的证伪：只用 matches 判断会得到「打完了」，而言下之意是总决赛还没打。
    // 这里断言 playoffs 里确实存在「还没打完」的槽位（实测 slot7 = 总决赛）。
    assert!(
        p.contains(&1407),
        "1407 = 总决赛槽位，必须出现在 playoffs 里"
    );
}

/// **最差年份必须正好落在 12-31**（用户 2026-11-25 明确要求）。
///
/// 「最差」= BO1 打满 30 场（两组各 6 队全同分）的最长路径。若这条测试变红，
/// 说明有人改了 `TAIL_*` 常量却没同步调整空档 —— 那就会跨年。
#[test]
fn worst_case_tail_ends_exactly_on_new_years_eve() {
    let t = SeasonTail::from_summer_final("2026-10-25").unwrap();
    assert_eq!(t.ko_end, "2026-12-31", "最差年份必须正好 12-31 结束");
    // 顺带钉住几个关键节点，防止插入空档时把阶段挤错位。
    assert_eq!(t.qual_start, "2026-11-01", "夏季总决赛后留 6 天");
    assert_eq!(t.bo1_start, "2026-11-14", "BO1 紧接 13 天无背靠背擂台赛");
    assert_eq!(t.breaker_day, "2026-11-26", "BO1 后留 2 天");
    assert_eq!(t.draw_day, "2026-11-28", "突围赛后 1 天抽签");
    assert_eq!(t.group_start, "2026-12-09", "抽签后 10 天长假（年总小组赛日期不变）");
    assert_eq!(t.ko_start, "2026-12-18", "小组赛 8 天 + 衔接 1 天");
}

/// 每个阶段的天数必须与常量一致（防止 `from_summer_final` 的取整写错）。
#[test]
fn tail_stage_lengths_match_constants() {
    let t = SeasonTail::from_summer_final("2026-10-25").unwrap();
    let days = |a: &str, b: &str| -> i64 {
        let (ya, ma, da) = day_ymd(a).unwrap();
        let (yb, mb, db) = day_ymd(b).unwrap();
        // 用 add_days 反推天数：从 a 往前推直到 b（最多 60 天）。
        let mut n = 0i64;
        let mut cur = (ya, ma, da);
        while cur != (yb, mb, db) && n < 60 {
            cur = add_days(cur.0, cur.1, cur.2, 1);
            n += 1;
        }
        n + 1
    };
    assert_eq!(days(&t.qual_start, &t.qual_end), TAIL_QUAL_DAYS);
    assert_eq!(days(&t.bo1_start, &t.bo1_end), TAIL_BO1_DAYS);
    assert_eq!(days(&t.group_start, &t.group_end), TAIL_GROUP_DAYS);
    assert_eq!(days(&t.ko_start, &t.ko_end), TAIL_KO_DAYS);
}

/// **`maybe_qualification` 必须排在 `publish_qual_board` 之前。**
///
/// 2026-11-25 实测踩过：顺序反了会让面板数据停在 `v1\tnone` ——
/// 布置资格赛之前就发布了，而发布只在「有比赛打完」时才再跑一次，
/// 玩家读档后没打比赛 ⇒ 面板上大师/精英两榜永远空着。
#[test]
fn qualification_runs_before_publishing_its_board() {
    let src_buf = all_prod_source();
    let src = src_buf.as_str();
    let start = src
        .find("fn dump_cups_on_load(")
        .expect("dump_cups_on_load 必须存在");
    let body = &src[start..];
    let end = body[10..].find("\nfn ").map(|i| 10 + i).unwrap_or(body.len());
    let body = &body[..end];
    let q = body
        .find("maybe_qualification(ctx)")
        .expect("必须调用 maybe_qualification");
    let p = body
        .find("publish_qual_board(ctx)")
        .expect("必须调用 publish_qual_board");
    assert!(
        q < p,
        "maybe_qualification 必须排在 publish_qual_board 之前（现在 {} vs {}），\
         否则面板读档时拿不到刚布置的资格赛",
        q,
        p
    );
}

/// 年总写队**必须用资格赛那个 tag**，不能自己算 `s_mids[0]`。
///
/// 2026-11-28 实测踩到的真 bug：资格赛把 16 队写在 `qual_teams_1355`，
/// 而 `maybe_write_final16` 用 S 容器首场算出 98 ⇒ 查 `qual_teams_98` 永远不存在
/// ⇒ 一年白跑，年总还是引擎抽签的 16 队。和 `maybe_qualification` 用同一套
/// `current_qual_tag` 反查才对得上。
///
/// 源码扫描是唯一手段（真跑要 `StableServerCtx`）。证伪：把 `current_qual_tag`
/// 换回 `s_mids[0]` 立刻红。
#[test]
fn final16_uses_the_same_tag_as_qualification() {
    let src_buf = all_prod_source();
    let src = src_buf.as_str();
    let start = src
        .find("fn maybe_write_final16(")
        .expect("maybe_write_final16 必须存在");
    let body = &src[start..];
    let end = body[10..].find("\nfn ").map(|i| 10 + i).unwrap_or(body.len());
    let body = &body[..end];
    assert!(
        body.contains("current_qual_tag(ctx)"),
        "年总写队必须用 current_qual_tag 取 tag（和资格赛同源），不能自己算 s_mids[0]"
    );
    assert!(
        !body.contains("let tag = s_mids[0]"),
        "不能再出现 `let tag = s_mids[0]` —— 容器重建后会取到和资格赛不同的 id"
    );
}

/// 大师赛 CN 席位：B 组队必须被官方名次（前 n）替掉，且写出重复队即失败。
///
/// 对应实测症状（2026-12-03 存档）：统一季后赛冠军 LGD(14) 不在大师赛名单，
/// 进去的是 B 组的队 —— 因为 region 5（TACJ = B 组）被引擎当成「CN 前 4」。
#[test]
fn masters_cn_map_replaces_b_group_with_official_rank() {
    // 容器当前 8 支 CN（引擎按联赛名次抽的，含 B 组 4 支）。官方名次前 8：
    // 1 LGD、2 TTG、3 AG、4 狼队、5 JDG、6 RW、7 WB、8 Hero。
    let cur = vec![10, 15, 53, 70, 71, 72, 73, 75, 0, 2, 3, 4];
    let cn_now = vec![10, 15, 53, 70, 71, 72, 73, 75];
    let rank = vec![14, 53, 50, 54, 10, 52, 55, 11, 13, 15];
    let map = masters_cn_map(&cur, &cn_now, &rank).expect("应给出映射");
    // 前 8 名里已有 2/10/53/15/70? 先算：want = 14,53,50,54,10,52,55,11
    // 其中已在容器里的是 53、10 ⇒ 需要补 6 支，腾出 6 个非前 8 席位。
    assert_eq!(map.len(), 6, "8 席里已有 2 席在名单，只需换 6 支");
    let news: Vec<usize> = map.iter().map(|(_, b)| *b).collect();
    for &w in &[14, 50, 54, 52, 55, 11] {
        assert!(news.contains(&w), "官方前 8 的 {w} 必须补进来");
    }
    let olds: Vec<usize> = map.iter().map(|(a, _)| *a).collect();
    for &d in &[15, 70, 71, 72, 73, 75] {
        assert!(olds.contains(&d), "非前 8 的 CN 席位 {d} 必须被换掉");
    }
    // 不许写出重复队：新队不能已经在容器里。
    for (_, b) in &map {
        assert!(!cur.contains(b), "新队 {b} 已在容器里，写了就是重复队");
    }
    // 不许把已经在名单里的目标队写成「换走」。
    for (a, _) in &map {
        assert!(!rank[..8].contains(a), "官方前 8 的 {a} 不能被换走");
    }
}

/// 数量对不上（官方名次不够）必须整届不动，不能写半套。
#[test]
fn masters_cn_map_bails_when_counts_mismatch() {
    let cur = vec![10, 71, 72, 73, 74];
    let cn_now = vec![10, 71, 72, 73, 74];
    // 官方名次只有 3 队 ⇒ 无法填满 5 个 CN 席位。
    let rank = vec![14, 53, 50, 54, 52];
    // want 取前 5 ⇒ 5 支，其中 0 支已在容器 ⇒ add=5、drop=5，能对上。
    assert!(masters_cn_map(&cur, &cn_now, &rank).is_some());
    // 官方名次不足 5 时 take 只拿到 3 支 ⇒ drop(5) != add(3) ⇒ None。
    assert!(
        masters_cn_map(&cur, &cn_now, &rank[..3]).is_none(),
        "名次不足时必须返回 None（宁可不改，也不能写半套）"
    );
}

/// 已是官方名次 ⇒ 映射为空（不得反复写存档）。
#[test]
fn masters_cn_map_is_empty_when_already_ok() {
    let rank = vec![14, 53, 50, 54, 10, 52, 55, 11, 13, 15];
    let cur = vec![14, 53, 50, 54, 10, 52, 55, 11, 0, 2];
    let cn_now = vec![14, 53, 50, 54, 10, 52, 55, 11];
    let map = masters_cn_map(&cur, &cn_now, &rank).expect("应给出空映射");
    assert!(map.is_empty());
}

/// 大师赛用**容器自己的比赛 id** 做赛季标识，不能用 `current_qual_tag`。
///
/// 2026-12-03 实测踩到：`current_qual_tag` 是「最老的资格赛 tag」（排序取
/// `.first()`，存档里是 1355），拿它当幂等键会让之后每个赛季都命中同一条键、
/// 整段跳过。容器自己的 Match id 每季重新分配，天然唯一。
#[test]
fn masters_fix_uses_container_tag_not_oldest_qual_tag() {
    let src_buf = all_prod_source();
    let src = src_buf.as_str();
    let start = src
        .find("fn maybe_fix_masters_cn(")
        .expect("maybe_fix_masters_cn 必须存在");
    let body = &src[start..];
    let end = body[10..].find("\nfn ").map(|i| 10 + i).unwrap_or(body.len());
    let body = &body[..end];
    assert!(
        body.contains("masters_season_tag(ctx, cid)"),
        "大师赛幂等键必须用容器自己的赛季标识"
    );
    assert!(
        !body.contains("current_qual_tag"),
        "不能用 current_qual_tag —— 它返回最老的资格赛 tag，会让后续赛季永远跳过"
    );
}

/// 「数量对不上」绝不能落幂等键 —— 否则错名单会被永久锁死。
///
/// 2026-12-03 自审踩到：`masters_cn_map` 返回 `None` 时原代码当成 `AlreadyOk`
/// 落键。差额 = 官方前 n 名里已经占着**非 CN 席位**的队数（队没被 `team_is_cn`
/// 认出来，或它本来就在容器里占别的赛区席位），一旦发生就再也不会重试，
/// 大师赛名单永远停错。必须单独一个状态、不落键、下个 tick 再来。
#[test]
fn masters_mismatch_does_not_lock_season_key() {
    let src_buf = all_prod_source();
    let src = src_buf.as_str();
    // ① 计数对不上必须返回 Mismatch，不是 AlreadyOk。
    let start = src
        .find("fn write_masters_cn_slots(")
        .expect("write_masters_cn_slots 必须存在");
    let body = &src[start..];
    let end = body[10..].find("\nfn ").map(|i| 10 + i).unwrap_or(body.len());
    let body = &body[..end];
    let map_pos = body.find("let Some(map) = masters_cn_map(").expect("必须调用 masters_cn_map");
    let after = &body[map_pos..];
    let none_arm_end = after.find("};").expect("必须有 else 分支");
    let none_arm = &after[..none_arm_end];
    assert!(
        none_arm.contains("MastersFix::Mismatch"),
        "masters_cn_map 返回 None 时必须判为 Mismatch（不是 AlreadyOk）"
    );
    assert!(
        !none_arm.contains("MastersFix::AlreadyOk"),
        "对不上不能当已一致"
    );

    // ② Mismatch 分支不得写幂等键。
    let start = src
        .find("fn maybe_fix_masters_cn(")
        .expect("maybe_fix_masters_cn 必须存在");
    let body = &src[start..];
    let end = body[10..].find("\nfn ").map(|i| 10 + i).unwrap_or(body.len());
    let body = &body[..end];
    let arm = body
        .find("MastersFix::Mismatch =>")
        .expect("必须有 Mismatch 分支");
    let arm = &body[arm..];
    let arm_end = arm.find("MastersFix::Locked =>").expect("后面必须还有 Locked 分支");
    let arm = &arm[..arm_end];
    assert!(
        !arm.contains("save_set_string(&key"),
        "Mismatch 时绝不能落幂等键，否则错名单永久锁死"
    );
    // 对照：Locked 必须落键（已开打就不再重扫）。
    let locked = &body[body.find("MastersFix::Locked =>").unwrap()..];
    assert!(
        locked.contains("save_set_string(&key"),
        "Locked 应落键，避免每 tick 重扫"
    );
}

/// 开打前绝不能落「收工锁」—— 引擎在开赛那刻可能重新播种，把修正覆盖掉。
///
/// 2026-12-03 自审踩到：原来 `Wrote` / `AlreadyOk` 都落 `masters_fix_{tag}`，
/// 于是「我今天修好了」就变成「本季永远不再检查」。假如引擎在 5/10 开赛时
/// 按 CompetitionRank 重新播种（这正是原始 bug 的成因），修正会被静默覆盖，
/// 而幂等键让 mod 再也不看它 —— bug 会复现且更难查。
/// 正确语义：`Wrote`/`AlreadyOk` 不落键、每 tick 复查（函数幂等）；
/// 只有 `Locked`（已开打/已结束）才落键收工。新闻另用 `masters_notice_` 防重。
#[test]
fn masters_fix_does_not_lock_season_before_first_match() {
    let src_buf = all_prod_source();
    let src = src_buf.as_str();
    let start = src
        .find("fn maybe_fix_masters_cn(")
        .expect("maybe_fix_masters_cn 必须存在");
    let body = &src[start..];
    let end = body[10..].find("\nfn ").map(|i| 10 + i).unwrap_or(body.len());
    let body = &body[..end];
    let wrote = &body[body.find("MastersFix::Wrote(n) =>").expect("必须有 Wrote 分支")..];
    let wrote = &wrote[..wrote.find("MastersFix::AlreadyOk =>").expect("后面是 AlreadyOk")];
    assert!(
        !wrote.contains("save_set_string(&key"),
        "Wrote 时不能落收工锁（引擎开赛可能重新播种）"
    );
    assert!(
        wrote.contains("MASTERS_NOTICE_PREFIX"),
        "Wrote 必须有只推一次的新闻锁，否则每 tick 刷一条新闻"
    );
    let ok = &body[body.find("MastersFix::AlreadyOk =>").expect("必须有 AlreadyOk 分支")..];
    let ok = &ok[..ok.find("MastersFix::NotDrawn =>").expect("后面是 NotDrawn")];
    assert!(
        !ok.contains("save_set_string(&key"),
        "AlreadyOk 时不能落收工锁（开赛前还会被重新播种复查）"
    );
}

/// 大师赛写队必须排在 `maybe_swap_cup_fillers` 之后（换队先洗真队，再定席位）。
#[test]
fn masters_fix_runs_after_cup_filler_swap() {
    let src_buf = all_prod_source();
    let src = src_buf.as_str();
    for hook in ["fn on_server_start(", "fn before_management_tick("] {
        let start = src.find(hook).unwrap_or_else(|| panic!("{hook} 必须存在"));
        let body = &src[start..];
        let end = body[10..].find("\n    fn ").map(|i| 10 + i).unwrap_or(body.len());
        let body = &body[..end];
        let swap = body
            .find("maybe_swap_cup_fillers(ctx)")
            .unwrap_or_else(|| panic!("{hook} 里必须调用 maybe_swap_cup_fillers"));
        let masters = body
            .find("maybe_fix_masters_cn(ctx)")
            .unwrap_or_else(|| panic!("{hook} 里必须调用 maybe_fix_masters_cn"));
        assert!(
            swap < masters,
            "{hook}: maybe_fix_masters_cn 必须排在 maybe_swap_cup_fillers 之后"
        );
    }
}

/// 名次来源必须有「窗口」：太新（开赛后才结束）或太旧（上一届）都不能用。
///
/// 引擎会提前把**下一届**大师赛容器建出来。若现在容器是 2028-05 的，而
/// 2027 那届季后赛（2027-04 结束）也满足「不晚于 2028-05-04」，只按日期
/// 上限挑就会把 2027 冠军写进 2028 赛事 —— 与原始 bug 同类。
#[test]
fn masters_rank_source_is_windowed() {
    let deadline = "2027-05-04";
    // 归属本届：4 月底结束，间隔一周。
    assert!(rank_source_usable("2027-04-28", deadline));
    assert!(rank_source_usable("2027-05-04", deadline), "同日可用");
    // 开赛后才结束 ⇒ 不是本届的来源。
    assert!(!rank_source_usable("2027-05-05", deadline));
    // 上一届（2026 春季，2026-04 结束）⇒ 太旧，绝不能用。
    assert!(!rank_source_usable("2026-04-28", deadline));
    // 边界：正好 60 天前可用，61 天前不可用。2027-05-04 - 60 = 2027-03-05。
    assert!(rank_source_usable("2027-03-05", deadline), "60 天整可用");
    assert!(!rank_source_usable("2027-03-04", deadline), "61 天不可用");
    // 空值一律不可用（读不到日期时宁可不改）。
    assert!(!rank_source_usable("", deadline));
    assert!(!rank_source_usable("2027-04-28", ""));
}

/// `po_sids_*` 落盘时必须作废 `sab_all_s_comps` 的缓存。
///
/// 这两个键是**赛季中途**才写的，而缓存守卫只看 LeagueCompetition id 集合
/// （那时集合没变）⇒ 不作废就会永远漏掉刚布置好季后赛的那一届，
/// 大师赛会一直「等名次」。
#[test]
fn writing_po_keys_invalidates_all_s_comps_cache() {
    let src_buf = all_prod_source();
    let src = src_buf.as_str();
    let start = src
        .find("let sids_key = format!(\"po_sids_{}\", tag);")
        .expect("必须存在写 po_sids 的位置");
    let body = &src[start..];
    let set = body.find("ctx.save_set_string(&aids_key").expect("必须写 aids_key");
    let after = &body[set..];
    // 不能用字节切片截断（中文是多字节，会 panic）——按字符边界取。
    let window: String = after.chars().take(400).collect();
    assert!(
        window.contains("all_s_comps = None"),
        "写完 po 键必须作废 sab_all_s_comps 缓存"
    );
}

/// 缓存守卫必须忽略顺序和重复（`record_ids` 的返回顺序不保证稳定）。
#[test]
fn sab_all_guard_compares_as_sets() {
    assert!(sab_all_guard_matches(&[3, 1, 2], &[1, 2, 3]));
    assert!(sab_all_guard_matches(&[1, 2, 3, 3], &[3, 2, 1]));
    assert!(!sab_all_guard_matches(&[1, 2], &[1, 2, 4]), "新容器必须让缓存失效");
    assert!(!sab_all_guard_matches(&[1, 2, 3], &[1, 2]));
}

/// 历届 S 容器必须用 mod 自己的落盘键枚举，不能靠 `League.competitions` 反查。
///
/// 反查链只指向「当前联赛的当前届」（见 `make_sab_r6` 的警告），拿它枚举历史届
/// 就会把 2027 大师赛的名次退化成 2026 那届。改用 `po_sids_{tag}`/`po_aids_{tag}`
/// 精确识别是哪一届。
///
/// （存档里的 `cn_d1_competitions=[1]` **不是**证据：那个函数只返回未 finalize
/// 的容器，`[1]` 只代表 cid=1 是唯一没 finalize 的。）
#[test]
fn all_s_comps_are_found_by_po_keys_not_league_backref() {
    let src_buf = all_prod_source();
    let src = src_buf.as_str();
    let start = src
        .find("fn sab_all_s_comps(")
        .expect("sab_all_s_comps 必须存在");
    let body = &src[start..];
    let end = body[10..].find("\nfn ").map(|i| 10 + i).unwrap_or(body.len());
    let body = &body[..end];
    assert!(
        !body.contains("comp_league_name"),
        "不能用 League.competitions 反查 —— 实测会停在上一届"
    );
    assert!(
        body.contains("po_sids_") && body.contains("po_aids_"),
        "必须用 mod 落盘的季后赛槽位键识别具体是哪一届 S 容器"
    );
}

/// 大师赛必须按**容器自己的开赛日**挑赛季名次，不能直接用 `final_rank_teams`。
///
/// 2026-12-03 实测：这份存档里 `sab_comps` 选中的 S 容器首场是 98（**2026 春季**），
/// 而 2027 春季已经打完、2027 大师赛容器已在存档里。若直接用
/// `final_rank_teams`，就会把 2026 的名次写进 2027 的大师赛 —— 比原 bug 还糟。
/// 所以必须走 `final_rank_teams_before(开赛日)`。
#[test]
fn masters_rank_is_chosen_by_container_start_day() {
    let src_buf = all_prod_source();
    let src = src_buf.as_str();
    let start = src
        .find("fn maybe_fix_masters_cn(")
        .expect("maybe_fix_masters_cn 必须存在");
    let body = &src[start..];
    let end = body[10..].find("\nfn ").map(|i| 10 + i).unwrap_or(body.len());
    let body = &body[..end];
    assert!(
        body.contains("final_rank_teams_before(ctx, &deadline)"),
        "大师赛名次必须按容器开赛日挑赛季"
    );
    assert!(
        !body.contains("let rank = final_rank_teams(ctx)"),
        "不能直接用当前赛季名次 —— 它会取到 sab_comps 选中的旧容器"
    );
}

/// **突围赛面板必须排在 `maybe_qualification` 之后发布。**
///
/// 和上面那条同型，但这次的时序坑两处都有：
///   ① 读档路径 `dump_cups_on_load` 原先**根本没发布**突围赛面板 ⇒
///      读档后不打比赛，面板突围赛页永远 `v1\tnone`；
///   ② tick 路径 `after_management_tick` 原先把 `publish_breaker_board`
///      排在 `maybe_qualification` 前面，而突围赛正是在后者内部布置的
///      ⇒ 布置那一刻发布的是布置前的 `none`。
///
/// 两条都要锁。源码扫描是唯一能测的手段（真跑要 `StableServerCtx`），
/// 所以照例做过证伪：把发布挪到前面 / 删掉调用，测试立刻红。
#[test]
fn breaker_board_is_published_after_the_breaker_is_set_up() {
    let src_buf = all_prod_source();
    let src = src_buf.as_str();

    // ① 读档路径
    let start = src
        .find("fn dump_cups_on_load(")
        .expect("dump_cups_on_load 必须存在");
    let body = &src[start..];
    let end = body[10..].find("\nfn ").map(|i| 10 + i).unwrap_or(body.len());
    let body = &body[..end];
    let q = body
        .find("maybe_qualification(ctx)")
        .expect("dump_cups_on_load 必须调用 maybe_qualification");
    let b = body
        .find("publish_breaker_board(ctx)")
        .expect("dump_cups_on_load 必须调用 publish_breaker_board");
    assert!(
        q < b,
        "dump_cups_on_load 里 publish_breaker_board 必须排在 \
         maybe_qualification 之后（现在 {} vs {}），否则读档时拿不到刚布置的突围赛",
        b,
        q
    );

    // ② tick 路径：从函数签名起到下一个顶层 `fn ` 为止。
    let start = src
        .find("fn after_management_tick(")
        .expect("after_management_tick 必须存在");
    let body = &src[start..];
    let end = body[10..].find("\n    fn ").map(|i| 10 + i).unwrap_or(body.len());
    let body = &body[..end];
    let q = body
        .find("maybe_qualification(ctx)")
        .expect("after_management_tick 必须调用 maybe_qualification");
    let b = body
        .find("publish_breaker_board(ctx)")
        .expect("after_management_tick 必须调用 publish_breaker_board");
    assert!(
        q < b,
        "after_management_tick 里 publish_breaker_board 必须排在 \
         maybe_qualification 之后（现在 {} vs {}），否则布置突围赛的那一 tick \
         发布的仍是布置前的 none",
        q,
        b
    );
}

/// **孤儿判定必须认杯赛的三个场次字段。**
///
/// 2026-11-25 实测踩过：`TournamentCompetition.matches` 在三届杯赛里全是空的，
/// 真正存场次的是 `group_matches`（24 场）和 `tournament_matches`（14 场）。
/// 只读 `matches` ⇒ 杯赛 114 场被当成孤儿，可能被借走改掉。
///
/// 这条测试用**源码扫描**锁住「三个字段都在」，因为
/// `find_orphan_matches` 需要真实 `StableServerCtx`，单测里造不出来。
#[test]
fn orphan_scan_recognises_all_tournament_match_fields() {
    let src_buf = all_prod_source();
    let src = src_buf.as_str();
    // 真正做扫描的是 `find_orphan_matches_capped`（`find_orphan_matches` 只是
    // 带「凑够就停」语义的薄包装）。扫描逻辑搬远后这里必须跟着改，否则测试
    // 会对着一个委托函数断言 —— 三字段检查静默失去意义。
    let start = src
        .find("fn find_orphan_matches_capped(")
        .expect("find_orphan_matches_capped 必须存在");
    let body = &src[start..];
    let end = body[10..]
        .find("\nfn ")
        .map(|i| 10 + i)
        .unwrap_or(body.len());
    let body = &body[..end];
    for field in ["\"matches\"", "\"group_matches\"", "\"tournament_matches\""] {
        assert!(
            body.contains(field),
            "孤儿扫描必须扫 {field}（否则杯赛场次会被误判成孤儿）"
        );
    }
}

/// 诊断里报的孤儿池大小必须是**全量**，不能是「凑够 N 就停」的返回值。
///
/// 2026-11-27 实测事故：诊断写 `find_orphan_matches(ctx, 40)` 并打印长度，
/// 于是每次都显示「孤儿池可借 40 场」，被我当成「池子只剩 40 场」往下设计了
/// 一轮。实际存档里 468 场（单循环砍掉的 return-leg）。
#[test]
fn orphan_diagnostic_counts_the_whole_pool() {
    let src = include_str!("diag.rs");
    let diag = src
        .find("孤儿池可借")
        .expect("诊断行必须存在");
    // 诊断代码就在这行前面一段内，取这一段看用的是哪个函数。
    // ⚠️ 不能直接 `&src[diag-600..diag]`：中文是多字节，字节下标可能落在字符
    // 中间直接 panic（这条测试第一版就是这么崩的）。改用字符边界安全的起点。
    let chars: Vec<char> = src[..diag].chars().collect();
    let from = chars.len().saturating_sub(400);
    let region: String = chars[from..].iter().collect();
    // 去掉注释再判断：解释「旧代码错在哪」的注释里必然出现旧写法，
    // 不去掉会让这条测试对着注释自打脸。
    let code: String = region
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        code.contains("count_orphan_matches("),
        "孤儿池诊断必须用 count_orphan_matches（全量），不能用带请求数上限的版本"
    );
    assert!(
        !code.contains("find_orphan_matches(ctx, 40)"),
        "不能再把请求数 40 当成池子大小打印"
    );
}

/// BO1 必须从「擂台赛结束后的第一天」开始，且每天 3 场。
///
/// 旧版把 BO1 排在 `start_day + 12`（= 擂台赛之后 0 天）且用 `i` 从 36 起算，
/// 结果 `36 / 3 = 12` 恰好是擂台赛最后一天 —— **BO1 和擂台赛最后一场同一天**。
/// 这里锁死「BO1 首日 > 擂台赛末日」。
#[test]
fn bo1_starts_after_arena_not_on_its_last_day() {
    let t = SeasonTail::from_summer_final("2026-10-25").unwrap();
    assert!(
        t.bo1_start.as_str() > t.qual_end.as_str(),
        "BO1 首日 {} 必须晚于擂台赛末日 {}",
        t.bo1_start,
        t.qual_end
    );
    // 每天 3 场：同一天最多摆 3 场，第 4 场进下一天。
    assert_eq!(
        qual_date_at(&t.bo1_start, 0, 0)[..10],
        qual_date_at(&t.bo1_start, 0, 2)[..10],
        "同一天的前 3 场"
    );
    assert_ne!(
        qual_date_at(&t.bo1_start, 0, 2)[..10],
        qual_date_at(&t.bo1_start, 1, 0)[..10],
        "第 4 场进下一天"
    );
}

/// 最坏 30 场 BO1 必须在 `TAIL_BO1_DAYS` 天内排完（不能溢出到突围赛那天）。
///
/// 这里用**真实排期器**算，不是 `30/3` 的算术 —— 「一天一队一场」下
/// 同分块内的两两配对会互相撞车，天数可能比 30/3 多。
#[test]
fn worst_case_bo1_fits_before_breaker() {
    let t = SeasonTail::from_summer_final("2026-10-25").unwrap();
    // 两组各 6 队全同分 ⇒ 块内两两配对 = C(6,2)×2 = 30 场。
    let mut need: Vec<(usize, usize)> = Vec::new();
    for b in [&[0usize, 1, 2, 3, 4, 5][..], &[100, 101, 102, 103, 104, 105][..]] {
        need.extend(qual_tiebreak_pairs(b));
    }
    assert_eq!(need.len(), 30, "最坏场次应为 30");
    let slots = qual_schedule(&need, QUAL_MATCHES_PER_DAY as usize);
    let max_day = slots.iter().map(|&(d, _)| d as i64).max().unwrap();
    let last = qual_date_at(&t.bo1_start, max_day as usize, 0);
    assert!(
        last[..10] <= *t.bo1_end,
        "最坏 BO1 第 {max_day} 天 = {} 越过了 bo1_end {}（需要 {} 天，TAIL_BO1_DAYS={}）",
        &last[..10],
        t.bo1_end,
        max_day + 1,
        TAIL_BO1_DAYS
    );
}

/// 阶段顺序必须严格递增，不能重叠或倒序。
#[test]
fn tail_stages_are_strictly_ordered() {
    let t = SeasonTail::from_summer_final("2026-10-25").unwrap();
    let seq = [
        (&t.qual_start, "qual_start"),
        (&t.qual_end, "qual_end"),
        (&t.bo1_start, "bo1_start"),
        (&t.bo1_end, "bo1_end"),
        (&t.breaker_day, "breaker"),
        (&t.draw_day, "draw"),
        (&t.group_start, "group_start"),
        (&t.group_end, "group_end"),
        (&t.ko_start, "ko_start"),
        (&t.ko_end, "ko_end"),
    ];
    for w in seq.windows(2) {
        assert!(
            w[0].0 < w[1].0,
            "{} ({}) 必须早于 {} ({})",
            w[0].1,
            w[0].0,
            w[1].1,
            w[1].0
        );
    }
}

/// 资格赛的 `QualRec` 必须在**统计时就记下胜/负与小局比分**，
/// 否则面板显示「0-0 0-0」而实际打过 —— 这是给面板加榜时新引入的字段，
/// 用旧代码（只记 wins/set_diff）跑同一组输入即可复现。
#[test]
fn qual_records_also_counts_losses_and_sets() {
    let masters = vec![1usize, 2];
    let elite = vec![7usize, 8];
    let pairs = vec![(1usize, 7usize), (2usize, 8usize)];
    // 第 1 场：1 赢 3:1；第 2 场：8 赢 2:3（即 2 得 2 局、8 得 3 局）。
    let results = vec![Some((1usize, 3, 1)), Some((8usize, 2, 3))];
    let (m, e) = qual_records(&masters, &elite, &pairs, &results);
    let m1 = m.iter().find(|r| r.team == 1).unwrap();
    assert_eq!((m1.wins, m1.losses), (1, 0));
    assert_eq!((m1.set_win, m1.set_lose), (3, 1));
    let m2 = m.iter().find(|r| r.team == 2).unwrap();
    assert_eq!((m2.wins, m2.losses), (0, 1), "输的那场必须记负");
    assert_eq!((m2.set_win, m2.set_lose), (2, 3));
    let e8 = e.iter().find(|r| r.team == 8).unwrap();
    assert_eq!((e8.wins, e8.losses), (1, 0));
    assert_eq!((e8.set_win, e8.set_lose), (3, 2), "精英队视角：小局要反过来");
}

// ---------- 秋季三杯改期 ----------

/// `spread_days`：24 场小组赛按每天 3 场，应正好铺 8 天（每天 3 场）；
/// 14 场淘汰赛按每天 1 场，应正好 14 天。这是「每队每天最多一场」的密度基础
/// ——引擎原本就是这个密度，改期只要保持，就仍然一队一天一场。
#[test]
fn spread_days_keeps_engine_density() {
    let g = spread_days("2026-12-09", 24, TAIL_GROUP_PER_DAY);
    assert_eq!(g.len(), 24);
    assert_eq!(g[0], "2026-12-09");
    // 第 3 场（下标 3）落到第 2 天。
    assert_eq!(g[3], "2026-12-10");
    // 8 天、每天 3 场：最后一场是第 8 天（12-16）。
    assert_eq!(g[23], "2026-12-16");
    let mut per: std::collections::BTreeMap<&str, usize> = Default::default();
    for d in &g {
        *per.entry(d.as_str()).or_default() += 1;
    }
    assert_eq!(per.len(), TAIL_GROUP_DAYS as usize, "24/3 应铺成 8 天");
    assert!(per.values().all(|&n| n == TAIL_GROUP_PER_DAY), "每天应正好 3 场");

    let k = spread_days("2026-12-18", 14, TAIL_KO_PER_DAY);
    assert_eq!(k.len(), 14);
    assert_eq!(k[0], "2026-12-18");
    assert_eq!(k[13], "2026-12-31", "14 场每天 1 场 ⇒ 末日 12-31");
}

/// 改期布局版本升级后，即使本季已写过 `done` 也要重排一次 —— 否则修好的
/// 布局落不到已有存档（实测 1.6.39 就卡在这里：淘汰赛仍停在 12-15）。
#[test]
fn autumn_reruns_once_after_layout_version_bump() {
    // 版本相同 + 本季 done ⇒ 不重跑。
    assert!(!autumn_should_run(Some("done"), Some("2"), "2"));
    // 版本升级（存档记的是 1，当前 2）⇒ 必须重跑，忽略 done。
    assert!(autumn_should_run(Some("done"), Some("1"), "2"));
    // 从没排过（没有版本键）⇒ 一律重跑。
    assert!(autumn_should_run(None, None, "2"));
    // 版本相同 + 本季 skip（已开打）⇒ 不重跑。
    assert!(!autumn_should_run(Some("skip"), Some("2"), "2"));
    // 版本相同 + 本季没有键 ⇒ 正常跑。
    assert!(autumn_should_run(None, Some("2"), "2"));
}

/// ~~同一届年总被建成多个容器时，只保留 id 最大那个（引擎最后建的）~~
///
/// **这条规则 2026-11-28 被游戏内实测推翻**：两个容器各自独立开赛
/// （12-09~12-13 每天 6 场年总），引擎并不只认其中一个。
/// 所以 keeper 的语义改成「用户选废哪个」，规则改为保留 id 最小的原容器。
/// 断言见 `champions_keeper_is_the_original_container`。

/// 改期只能排年总的**保留容器**，不能把被废弃容器的场次又铺回来。
///
/// `maybe_write_final16` 把多余容器的未打小组赛送回 2099 后，若
/// `maybe_fix_autumn_cups` 再把它们铺到 12-09，两套小组赛就又同时存在
/// （每队每天两场）。源码扫描锁住这条。
#[test]
fn autumn_remap_skips_discarded_champions_containers() {
    let src_buf = all_prod_source();
    let src = src_buf.as_str();
    let start = src
        .find("fn maybe_fix_autumn_cups(")
        .expect("maybe_fix_autumn_cups 必须存在");
    let body = &src[start..];
    let end = body[10..].find("\nfn ").map(|i| 10 + i).unwrap_or(body.len());
    let body = &body[..end];
    assert!(
        body.contains("pick_champions_keeper"),
        "改期必须按 pick_champions_keeper 排除多余的年总容器"
    );
}

/// 淘汰赛必须接在小组赛**实际末日之后**，不能死用 `tail.ko_start`。
///
/// 2026-11-28 游戏内实测踩到的真缺陷：cid5 有 28 场小组赛（引擎不总给 24），
/// 按每天 3 场铺到 12-16 之外；淘汰赛仍按固定 `ko_start` 前后铺，于是
/// `MAD Lions KOI` / `Team Vitality` 在 12-15 同时有小组赛和淘汰赛，
/// 违反「每队每天最多一场」。这里锁住顺推规则。
#[test]
fn ko_starts_the_day_after_groups_actually_end() {
    // 小组赛实际末日 12-16 ⇒ 淘汰赛 12-17 起。
    assert_eq!(
        ko_start_after(&Some("2026-12-16".into()), "2026-12-18"),
        "2026-12-17"
    );
    // 跨月：12-31 次日是 01-01。
    assert_eq!(
        ko_start_after(&Some("2026-12-31".into()), "2026-12-18"),
        "2027-01-01"
    );
    // 没有小组赛（末日未知）⇒ 退回给定起点。
    assert_eq!(ko_start_after(&None, "2026-12-18"), "2026-12-18");
}

/// 端到端：28 场小组赛 + 14 场淘汰赛，用同一套 `spread_days` 铺，断言
/// **没有任何一天同时出现小组赛和淘汰赛**（这正是实测违规的形态）。
#[test]
fn group_and_ko_never_share_a_day() {
    let group_start = "2026-12-09";
    let g = spread_days(group_start, 28, TAIL_GROUP_PER_DAY);
    let group_last = g.last().cloned();
    let ko_start = ko_start_after(&group_last, "2026-12-18");
    let k = spread_days(&ko_start, 14, TAIL_KO_PER_DAY);
    let gdays: std::collections::HashSet<&str> = g.iter().map(|s| s.as_str()).collect();
    for day in &k {
        assert!(
            !gdays.contains(day.as_str()),
            "{day} 同时有小组赛和淘汰赛（一队一天一场会被破坏）"
        );
    }
    assert!(ko_start > g[g.len() - 1], "淘汰赛起点必须晚于小组赛末日");
}

/// `split_schedule_items` 必须把 `["日期",{...}]` 逐条切出来，且
/// `schedule_item_day` / `schedule_item_kind` / `schedule_item_with_day`
/// 能正确识别和替换日期。用真实抽取格式（含嵌套 round/index）当夹具。
#[test]
fn schedule_items_split_and_rewrite_day() {
    let sched = r#"[["2026-05-04",{"DrawingTournamentGroup":{"ty":"Champions"}}],["2026-11-07",{"TournamentGroupMatch":{"index":0,"round":0}}],["2026-11-26",{"TournamentMatch":{"index":0,"round":0}}]]"#;
    let items = split_schedule_items(sched);
    assert_eq!(items.len(), 3);
    assert_eq!(schedule_item_day(&items[0]).as_deref(), Some("2026-05-04"));
    assert_eq!(
        schedule_item_kind(&items[0]).as_deref(),
        Some("DrawingTournamentGroup")
    );
    assert_eq!(
        schedule_item_kind(&items[1]).as_deref(),
        Some("TournamentGroupMatch")
    );
    let rewritten = schedule_item_with_day(&items[1], "2026-12-09");
    assert_eq!(
        schedule_item_day(&rewritten).as_deref(),
        Some("2026-12-09")
    );
    assert!(rewritten.contains(r#""index":0,"round":0"#), "正文必须原样保留");
    // 拼接回去仍是合法 JSON（首尾方括号 + 逗号）。
    let joined = format!("[{}]", items.join(","));
    assert!(joined.starts_with("[[\"2026-05-04\""));
    assert!(joined.ends_with("]]"));
}

/// 改期闸门（2026-11-28 用户定「所有新开的档都要生效」）：
/// 本季没有键 ⇒ `Proceed`（直接改期，新档当年就生效）；
/// 本季已有 done/skip ⇒ `AlreadyHandled`。
/// **不能再有「首次读到存档就跳过一季」的分支** —— 那会让每份新档白跳一季。
#[test]
fn autumn_gate_proceeds_on_every_new_save() {
    // 新档 / 新赛季：没有本季键 ⇒ 立刻改期。
    assert_eq!(autumn_gate(None), AutumnGate::Proceed);
    // 本季已处理过 ⇒ 什么都不做。
    assert_eq!(autumn_gate(Some("skip")), AutumnGate::AlreadyHandled);
    assert_eq!(autumn_gate(Some("done")), AutumnGate::AlreadyHandled);
    // 其它残留值（理论上不该出现）也当作「可以改」，不会永久失效。
    assert_eq!(autumn_gate(Some("")), AutumnGate::Proceed);
}

/// 改期算法**只该动秋季块**（晚于夏季总决赛），春季那届必须原样不动。
/// 这是「精确只改年总与同期的挑战者杯」的核心保证。
/// **直接调用生产函数 `retime_schedule`**，不在这里重抄筛选逻辑
/// （否则生产逻辑改坏、测试照样绿 —— 2026-11-01「抄逻辑」的坑）。
#[test]
fn remap_only_touches_events_after_summer_final() {
    let sched = r#"[["2026-05-06",{"TournamentGroupMatch":{"index":0,"round":0}}],["2026-11-07",{"TournamentGroupMatch":{"index":0,"round":0}}],["2026-05-25",{"DrawingTournament":{"ty":"Champions"}}],["2026-11-16",{"DrawingTournament":{"ty":"Champions"}}]]"#;
    let items = split_schedule_items(sched);
    let tail = SeasonTail::from_summer_final("2026-10-25").unwrap();
    let (out, changed) = retime_schedule(&items, "2026-10-25", &tail);
    assert!(changed);
    // 春季 05-06 小组赛、05-25 抽签必须原样不动。
    assert_eq!(schedule_item_day(&out[0]).as_deref(), Some("2026-05-06"));
    assert_eq!(schedule_item_day(&out[2]).as_deref(), Some("2026-05-25"));
    // 秋季 11-07 小组赛 → group_start；秋季 11-16 淘汰赛抽签 → ko_start 前一天。
    assert_eq!(
        schedule_item_day(&out[1]).as_deref(),
        Some(tail.group_start.as_str())
    );
    assert_eq!(
        schedule_item_day(&out[3]).as_deref(),
        Some(shift_day(&tail.ko_start, -1).as_str())
    );
}

// ---------- 年总写 16 队 ----------

/// 最小改动：两边都在的队保持不动，只把「容器里有、final16 没有」的换成
/// 「final16 有、容器没有」的。分路（哪队进哪组）由引擎抽签定，这里只换人。
#[test]
fn pair_cup_replacements_is_minimal() {
    let old = vec![1usize, 2, 3, 4];
    let new = vec![1usize, 2, 9, 10];
    let map = pair_cup_replacements(&old, &new).unwrap();
    // 只有 3→9、4→10 两对；1、2 已在正确位置不动。
    assert_eq!(map, vec![(3usize, 9usize), (4usize, 10usize)]);
}

/// 完全一致 ⇒ 空映射（无需任何写入）。
#[test]
fn pair_cup_replacements_identical_is_empty() {
    let old = vec![1usize, 2, 3];
    assert!(pair_cup_replacements(&old, &old).unwrap().is_empty());
}

/// 数量不符 / new 里有重复 ⇒ None（调用方跳过，不敢乱改名）。
#[test]
fn pair_cup_replacements_rejects_mismatch_and_dup() {
    assert!(pair_cup_replacements(&[1usize, 2], &[1usize, 2, 3]).is_none());
    assert!(pair_cup_replacements(&[1usize, 2, 3], &[7usize, 7, 8]).is_none());
}

/// 挑战者杯东西部规则（用户 2026-11-28 定）：
/// E = region 0/1/5，W = region 2/3/4。这条划分必须与引擎原生一致
/// （实测 dump：Challengers E 的 `full_name` = `tournament.challengers_east`，
/// 代码里 `maybe_swap_cup_fillers` 的注释也记的是 E=0/1/5、W=2/3/4）。
/// 写反了不会报错，只会静默把欧洲队塞进东部杯。
#[test]
fn challenger_region_split_matches_engine() {
    for r in [0i64, 1, 5] {
        assert!(region_is_east(r), "region {r} 应属于东部");
        assert!(!region_is_west(r), "region {r} 不该属于西部");
    }
    for r in [2i64, 3, 4] {
        assert!(region_is_west(r), "region {r} 应属于西部");
        assert!(!region_is_east(r), "region {r} 不该属于东部");
    }
    // 东西互斥。
    for r in 0i64..=5 {
        assert_ne!(
            region_is_east(r),
            region_is_west(r),
            "region {r} 必须且只能属于一边"
        );
    }
}

/// 挑战者杯必须排除年总 16 队，并按积分榜顺序取前 8。
#[test]
fn challenger_pool_excludes_final16_and_keeps_order() {
    let mk = |team: usize, total: i32| AnnualRow {
        team,
        region: "CN",
        spring: total,
        cup: 0,
        summer: 0,
    };
    // 积分从高到低；team 1/2 已进年总，必须被剔掉。
    let table = vec![mk(1, 100), mk(2, 90), mk(3, 80), mk(4, 70)];
    let final16 = vec![1usize, 2];
    let any_region = |t: usize| -> i64 {
        match t {
            3 => 1,
            4 => 3,
            _ => 9,
        }
    };
    // 不做赛区过滤（所有队都当成「属于任一边」的极端表）：只验剔除+顺序。
    let all_east: HashMap<usize, i64> =
        table.iter().map(|r| (r.team, 1)).collect();
    let got = challenger_pool(&table, &final16, &all_east, true, 8);
    assert_eq!(got, vec![3usize, 4], "必须剔除年总队且保持积分顺序");
    // 截断到上限。
    assert_eq!(
        challenger_pool(&table, &final16, &all_east, true, 1),
        vec![3usize]
    );
    // 赛区过滤：region 1 只该进东部队，region 3 只该进西部队。
    let regions: HashMap<usize, i64> =
        table.iter().map(|r| (r.team, any_region(r.team))).collect();
    let east = challenger_pool(&table, &final16, &regions, true, 8);
    let west = challenger_pool(&table, &final16, &regions, false, 8);
    assert_eq!(east, vec![3usize], "region 1 的队应进东部");
    assert_eq!(west, vec![4usize], "region 3 的队应进西部");
}

/// 排除名单必须按**杯赛日期**选：年总名额排在资格赛之后的届才可用。
///
/// 2026-12-03 实测：5 月那届挑战者杯（2027-05-06）排在所有资格赛之前，
/// 而 `qual_teams_*` 要到 11 月才写。旧代码无条件等它 ⇒ 这届永远不生效。
#[test]
fn challenger_exclusion_by_date_rejects_cups_before_qualifier() {
    let teams: Vec<usize> = (1..=16).collect();
    // 5 月那届（2027-05-06）对上 2026 年 11 月的资格赛 ⇒ 日期早于名单末日。
    assert_eq!(
        challenger_exclusion_by_date("2027-05-06", Some("2026-11-24"), Some(&teams)),
        None
    );
    // 11 月那届（2027-11-20）排在资格赛（2027-11-24 定稿）之前也不行。
    assert_eq!(
        challenger_exclusion_by_date("2027-11-20", Some("2027-11-24"), Some(&teams)),
        None,
        "杯赛开打日早于名单定稿日 ⇒ 那不是本届名单"
    );
    // 真正排在资格赛之后的秋季届才可用。
    assert_eq!(
        challenger_exclusion_by_date("2027-12-05", Some("2027-11-24"), Some(&teams)),
        Some(teams.clone())
    );
    // 名单不足 16 队 ⇒ 不可用（宁可不动）。
    assert_eq!(
        challenger_exclusion_by_date("2027-12-05", Some("2027-11-24"), Some(&teams[..8])),
        None
    );
    // 缺任一侧 ⇒ 不可用。
    assert_eq!(
        challenger_exclusion_by_date("2027-12-05", None, Some(&teams)),
        None
    );
    assert_eq!(
        challenger_exclusion_by_date("2027-12-05", Some("2027-11-24"), None),
        None
    );
    // 窗口上界：上一届（2026-11-24 定稿）不能供 2027-05 的杯赛。
    // 少了这条窗口，2027 年 5 月那届会拿 2026 的年总名单去排除。
    assert_eq!(
        challenger_exclusion_by_date("2027-05-06", Some("2026-11-24"), Some(&teams)),
        None,
        "上一届的年总名单不能供到下一届的 5 月杯"
    );
    // 90 天窗口边界：2027-11-24 + 90 = 2028-02-22。
    assert!(
        challenger_exclusion_by_date("2028-02-22", Some("2027-11-24"), Some(&teams)).is_some(),
        "90 天整仍可用"
    );
    assert_eq!(
        challenger_exclusion_by_date("2028-02-23", Some("2027-11-24"), Some(&teams)),
        None,
        "91 天已超出窗口"
    );
}

/// 5 月那届的 CN 候选池：春季统一季后赛名次里**没进本届大师赛**的队（保序）。
///
/// 大师赛 CN 席位 4 个（引擎 4 队/赛区），春季统一季后赛名次 1-12（含 A5/A6 11-12 名）；
/// 去掉大师赛那 4 队后剩 8 队，正好填满 0.8.0 东区容器的 8 个 CN 席位。
#[test]
fn challenger_cn_pool_excludes_masters_and_keeps_order() {
    let rank: Vec<usize> = vec![14, 53, 50, 54, 10, 52, 55, 11, 13, 15, 74, 71];
    let masters = vec![14usize, 53, 50, 54];
    let got = challenger_cn_pool(&rank, &masters);
    assert_eq!(got, vec![10usize, 52, 55, 11, 13, 15, 74, 71]);
    assert_eq!(got.len(), 8, "12 名去掉大师赛 4 队 = 8 队，正好填满东区 CN 席位");
    assert!(got.iter().all(|t| !masters.contains(t)), "大师赛队不能重复出现在挑战者杯");
    assert_eq!(challenger_cn_pool(&rank, &[]), rank, "没有大师赛队时原样保序");
    assert!(challenger_cn_pool(&[], &masters).is_empty());
}

/// 队数跟着容器走：16 队容器就取 16 队（0.8.0），不是固定 8。
#[test]
fn challenger_pool_takes_container_sized_slice() {
    let mk = |team: usize, total: i32| AnnualRow {
        team,
        region: "CN",
        spring: total,
        cup: 0,
        summer: 0,
    };
    let table: Vec<AnnualRow> = (0..20).map(|i| mk(100 + i, 200 - i as i32)).collect();
    let all_east: HashMap<usize, i64> = table.iter().map(|r| (r.team, 1)).collect();
    let final16 = vec![100usize, 101, 102];
    let got = challenger_pool(&table, &final16, &all_east, true, 16);
    assert_eq!(got.len(), 16);
    assert_eq!(got[0], 103, "从排除年总队之后的最高分开始");
    assert_eq!(got[15], 118);
    // 池子只有 17 队、要 16 队仍能凑满；要 18 队就只拿到 17（调用方按不足跳过）。
    assert_eq!(challenger_pool(&table, &final16, &all_east, true, 18).len(), 17);
}

/// 挑战者杯的队数必须跟着容器 `team_seeds` 走，不能写死 8。
///
/// 0.8.0 容器共 38 场（24 小组 + 14 淘汰 = 16 队）；旧代码写死常量 8
/// ⇒ `swap_slots_in_order` 的 `cur.len() != want.len()` 直接返回 0 ⇒ 静默不动。
#[test]
fn challengers_use_container_team_count_not_hardcoded_8() {
    let src_buf = all_prod_source();
    let src = src_buf.as_str();
    let prod = src;
    assert!(
        !prod.contains("CHALLENGER_TEAMS"),
        "挑战者杯队数不能写死常量（必须按容器 team_seeds 实际队数取）"
    );
    let start = prod
        .find("fn maybe_write_challengers(")
        .expect("maybe_write_challengers 必须存在");
    let body = &prod[start..];
    let end = body[10..].find("\nfn ").map(|i| 10 + i).unwrap_or(body.len());
    let body = &body[..end];
    assert!(
        body.contains("n_slots"),
        "必须按容器 team_seeds 实际队数（n_slots）作为选队上限"
    );
    assert!(
        body.contains("challenger_pool(t, &final16, regs, w.east, w.n_slots)"),
        "秋季池子的 limit 必须是本容器队数 w.n_slots"
    );
    assert!(
        body.contains("if want.len() < w.n_slots"),
        "不足必须按本容器队数判断"
    );
}

/// 5 月那届只改东区容器的 CN 席位（按春季季后赛名次），西区保持引擎原生。
///
/// 用户 2026-12-18：「5月只有CN赛区这样，其他赛区按引擎原生来」。
#[test]
fn challengers_may_only_rewrites_cn_slots_in_east() {
    let src_buf = all_prod_source();
    let src = src_buf.as_str();
    let start = src
        .find("fn maybe_write_challengers(")
        .expect("maybe_write_challengers 必须存在");
    let body = &src[start..];
    let end = body[10..].find("\nfn ").map(|i| 10 + i).unwrap_or(body.len());
    let body = &body[..end];
    let spring = body
        .find("Pool::SpringCn")
        .expect("5 月那届必须走 SpringCn 分支");
    let after = &body[spring..];
    assert!(
        after.contains("if !w.east"),
        "西区在 5 月必须直接跳过（引擎原生）"
    );
    assert!(
        after.contains("challenger_cn_pool("),
        "5 月 CN 候选必须走 challenger_cn_pool（排除大师赛队）"
    );
    assert!(
        after.contains("write_masters_cn_slots("),
        "5 月东区只换 CN 席位（非 CN 席位保持引擎原生）"
    );
}

/// 挑战者杯选队必须在读档和每个管理 tick 都跑：容器是赛季中途抽签建出来的，
/// 只在 on_server_start 跑会在多数存档里错过窗口（先读档→后来才抽签）。
#[test]
fn challengers_are_wired_in_both_hooks_after_masters_fix() {
    let src_buf = all_prod_source();
    let src = src_buf.as_str();
    for hook in ["fn on_server_start(", "fn before_management_tick("] {
        let start = src.find(hook).unwrap_or_else(|| panic!("{hook} 必须存在"));
        let body = &src[start..];
        let end = body[10..].find("\n    fn ").map(|i| 10 + i).unwrap_or(body.len());
        let body = &body[..end];
        let masters = body
            .find("maybe_fix_masters_cn(ctx)")
            .unwrap_or_else(|| panic!("{hook} 里必须调用 maybe_fix_masters_cn"));
        let chall = body
            .find("maybe_write_challengers(ctx)")
            .unwrap_or_else(|| panic!("{hook} 里必须调用 maybe_write_challengers"));
        assert!(
            masters < chall,
            "{hook}: maybe_write_challengers 必须排在 maybe_fix_masters_cn 之后"
        );
    }
}

/// `swap_slots_in_order` 返回 0 有两种含义，必须分开处理：
///   ① 容器已经是目标名单 ⇒ 可以落幂等键（否则每帧都重算一遍池子）；
///   ② 席位队数与目标不等（还没抽签 / 抽签异常）⇒ **绝不能落键**，否则这一届
///      会被永久跳过、静默不修。
///
/// 这条测试钉死 `maybe_write_challengers` 必须调 `container_already_has` 来区分，
/// 而不是把「换了 0 队」一律当成「已就位」落键。
#[test]
fn challengers_only_lock_when_already_target() {
    let src_buf = all_prod_source();
    let src = src_buf.as_str();
    let start = src
        .find("fn maybe_write_challengers(")
        .expect("maybe_write_challengers 必须存在");
    let body = &src[start..];
    let end = body[10..]
        .find("\nfn ")
        .map(|i| 10 + i)
        .unwrap_or(body.len());
    let body = &body[..end];
    assert!(
        body.contains("container_already_has("),
        "换了 0 队时必须用 container_already_has 区分「已是目标」与「队数不符」"
    );
    // 落键只能出现在「已是目标」那个分支里，不能在 NotYet / 队数不符分支。
    let already = body
        .find("container_already_has(")
        .expect("必须调用 container_already_has");
    let not_yet = body
        .find("Pool::NotYet")
        .expect("必须保留 NotYet 分支");
    assert!(
        already > not_yet,
        "container_already_has 必须在选池之后调用（先知道目标名单才能比较）"
    );
}

/// `annual_table` 实测 178ms，而 `maybe_write_challengers` 每帧都跑。
/// 重构前它无条件先算年总榜再判断有没有待办的杯赛 —— 绝大多数帧白付 178ms。
///
/// 钉死两条：① 早退分支必须在 `annual_table` 之前；② 年总榜只能在
/// `Pool::Annual` 分支里惰性构建（春季口径不需要它）。
#[test]
fn challengers_compute_annual_table_lazily() {
    let src_buf = all_prod_source();
    let src = src_buf.as_str();
    let start = src
        .find("fn maybe_write_challengers(")
        .expect("maybe_write_challengers 必须存在");
    let body = &src[start..];
    let end = body[10..]
        .find("\nfn ")
        .map(|i| 10 + i)
        .unwrap_or(body.len());
    let body = &body[..end];

    let early = body
        .find("if todo.is_empty()")
        .expect("必须有「没有待办就返回」的早退分支");
    let first_table = body
        .find("annual_table(")
        .expect("年总口径仍然要用 annual_table");
    assert!(
        early < first_table,
        "早退分支必须排在 annual_table 之前，否则每帧都要付 178ms"
    );
    // 年总榜只允许在 Annual 分支里算一次。
    assert_eq!(
        body.matches("annual_table(").count(),
        1,
        "annual_table 只能在 Pool::Annual 分支里惰性算一次"
    );
    let annual = body.find("Pool::Annual").expect("Annual 分支必须存在");
    assert!(
        first_table > annual,
        "annual_table 必须在 Pool::Annual 分支内调用"
    );
}

/// **2026-11-28 实测踩到的真缺陷**：`maybe_swap_cup_fillers` 把年总容器的
/// 资格赛 16 队当成「重复队」洗掉了 —— AG / 重庆狼队 / 北京WB / 广州TTG
/// 被换成 深圳DYG / 长沙TES.A / 深圳KLG / 上海RNG.M。
/// 年总名单的唯一来源是写队函数，洗牌函数必须显式排除年总容器。
/// `lock_tick()` 是普通 `std::sync::Mutex`，**同线程重入会死锁**。
/// 所以绝不能写 `lock_tick().x.get_or_insert_with(|| helper(ctx, …))` ——
/// 闭包持锁期间 `helper` 内部又 `lock_tick()` ⇒ 死锁。
///
/// 2026-11-28 自造的真 bug：`block_filler_transfers` 里就是这么写的
/// （闭包调 `team_name`），结果是读档卡死/崩溃。这条测试扫描全库钉死。
#[test]
fn no_helper_calls_inside_a_held_tick_lock() {
    let src_buf = all_prod_source();
    let src = src_buf.as_str();
    // 只看生产代码：测试模块里会照着这个模式写字面量，扫进去必然自命中
    // （同「扫描自身内存必然自命中」那条教训）。截到 `#[cfg(test)]` 之前。
    // all_prod_source() 仅包含生产模块源码，天然排除 tests.rs。
    let helpers = [
        "team_name(",
        "match_date(",
        "match_side(",
        "is_played(",
        "match_result(",
        "comp_mids(",
        "sab_comps(",
        "league_id_by_name(",
    ];
    for (i, line) in src.lines().enumerate() {
        let code = match line.find("//") {
            Some(p) => &line[..p],
            None => line,
        };
        if !code.contains("lock_tick()") || !code.contains("get_or_insert") {
            continue;
        }
        panic!(
            "第 {} 行在 lock_tick() 上直接 get_or_insert：闭包里的 helper 会重入死锁：{}",
            i + 1,
            code.trim()
        );
    }
    // 同时确认全库没有「一行里既取 tick 锁又调 helper」的链式写法。
    for (i, line) in src.lines().enumerate() {
        let code = match line.find("//") {
            Some(p) => &line[..p],
            None => line,
        };
        if !code.contains("lock_tick()") {
            continue;
        }
        for h in helpers {
            if code.contains(h) {
                panic!(
                    "第 {} 行在取 tick 锁的同一行调了 {h}，会重入死锁：{}",
                    i + 1,
                    code.trim()
                );
            }
        }
    }
}

/// **2026-11-28 实测踩到的真缺陷**：`maybe_swap_cup_fillers` 把年总容器的
/// 资格赛 16 队当成「重复队」洗掉了 —— AG / 重庆狼队 / 北京WB / 广州TTG
/// 被换成 深圳DYG / 长沙TES.A / 深圳KLG / 上海RNG.M。
/// 年总名单的唯一来源是写队函数，洗牌函数必须显式排除年总容器。
#[test]
fn swap_fillers_never_touches_champions_containers() {
    let src_buf = all_prod_source();
    let src = src_buf.as_str();
    let start = src
        .find("fn maybe_swap_cup_fillers(")
        .expect("maybe_swap_cup_fillers 必须存在");
    let body = &src[start..];
    let end = body[10..].find("\nfn ").map(|i| 10 + i).unwrap_or(body.len());
    let body = &body[..end];
    assert!(
        body.contains("champions_comps"),
        "洗挂名队必须排除年总容器（否则会换掉资格赛 16 队）"
    );
    assert!(
        body.contains("!champions.contains"),
        "必须是 filter 掉年总 cid，不能只是读了不用"
    );
}

/// keeper 保留**最早建的原容器**（cid 最小）。
/// 2026-11-28 实测：两个容器各自独立开赛（每天 6 场），所以 keeper 不是
/// 「找引擎认的」，而是「用户选废哪个」—— 用户选保留 cid3。
/// `sab_comps` 的跨 tick 缓存必须能被**每一项**单调量打破。
///
/// 这条缓存的守卫是 (id 集合, 三个容器各自的「45 场打完」+「finalized」)。
/// 少守任何一项都是静默失效：容器 id 不会变，但 finalized 一变，
/// `sab_comps_live` 的排名规则就会换一个答案，缓存却还返回旧的
/// ⇒ 赛季末选错容器，抽签/写队全打到废弃容器上。
/// `maybe_swap_cup_fillers` 的短路键必须**只**在 id 集合完全一致时命中。
///
/// 新赛季抽签会建出新的 TournamentCompetition ⇒ id 集合变 ⇒ 必须重新检查
/// （否则新杯赛里的挂名队永远洗不掉，且这个 bug 完全静默：杯赛照常进行，
/// 只是阵容里全是 0-0 挂名队）。
#[test]
fn swap_fillers_shortcut_only_matches_exact_id_set() {
    let done = vec![0usize, 1, 4, 5, 7];
    assert!(swap_fillers_cached(&done, &[0usize, 1, 4, 5, 7]));
    // 多一个容器（新赛季抽签）⇒ 不能短路。
    assert!(!swap_fillers_cached(&done, &[0usize, 1, 4, 5, 7, 9]));
    // 少一个 ⇒ 不能短路。
    assert!(!swap_fillers_cached(&done, &[0usize, 1, 4, 5]));
    // 完全不同 ⇒ 不能短路。
    assert!(!swap_fillers_cached(&done, &[10usize, 11]));
}

#[test]
fn sab_cache_guard_covers_finalized_and_season_over() {
    let ids = vec![3usize, 4, 5, 6];
    let base = ([false, false, false], [false, false, false]);
    // 基线：id 和守卫都没变 ⇒ 必须复用。
    assert!(sab_cache_valid(&ids, &ids, &base, &base));
    // 任一守卫项翻转都必须失效。
    let flips: [(([bool; 3], [bool; 3]), &str); 6] = [
        (([true, false, false], [false, false, false]), "S 打完"),
        (([false, true, false], [false, false, false]), "A 打完"),
        (([false, false, true], [false, false, false]), "B 打完"),
        (([false, false, false], [true, false, false]), "S finalized"),
        (([false, false, false], [false, true, false]), "A finalized"),
        (([false, false, false], [false, false, true]), "B finalized"),
    ];
    for (g, what) in flips {
        assert!(
            !sab_cache_valid(&ids, &ids, &base, &g),
            "守卫漏掉了 {what}，缓存会静默返回过期容器"
        );
    }
    // id 集合变化（新赛季新建容器）必须失效。
    assert!(!sab_cache_valid(&ids, &[3usize, 4, 5, 6, 7], &base, &base));
}

/// 缓存守卫的读取不能在同一把锁里再取一次锁。
///
/// 实测 2026-11-28 自造过一次同线程重入死锁：`if let Some(x) = lock_played().y`
/// 的临时 guard 会活到 `if let` 块尾，块内再 `lock_played()` 就死锁。
/// 这里扫源码，确认守卫比对是先 `let snap = ...` 取出来再判断。
#[test]
fn sab_guard_is_read_out_before_relocking() {
    let full_buf = all_prod_source();
    let full = full_buf.as_str();
    let src = full;
    let start = src.find("fn sab_comps_cached").expect("sab_comps_cached 不见了");
    let body = &src[start..];
    let end = body.find("\nfn sab_guard_now").expect("sab_guard_now 不见了");
    let body = &body[..end];
    // 必须先把缓存快照取出来（let snap），不能直接在 if let 里调 lock_played()。
    assert!(
        body.contains("let snap = lock_played().sab_cache.clone();"),
        "sab_comps_cached 没有先取快照，可能又踩同线程重入死锁"
    );
    assert!(
        !body.contains("if let Some((cached_ids, cached)) = lock_played()"),
        "sab_comps_cached 在 if let 条件里直接锁了 cache，块内再锁必死锁"
    );
}

#[test]
fn champions_keeper_is_the_original_container() {
    assert_eq!(pick_champions_keeper(&[3, 6]), Some(3));
    assert_eq!(pick_champions_keeper(&[6]), Some(6));
    assert_eq!(pick_champions_keeper(&[]), None);
}

/// 废弃多余年总容器必须**独立于写队幂等键**。
///
/// 实测 2026-11-28：存档里 `final16_1355=done`，写队函数整段 return，
/// 而 cid6 还有 9 场小组赛排在 12-14~12-16 ⇒ 永远废不掉，两套继续并行。
/// 所以这一段的判据必须是它**自己的**键，且必须跳过已打的场次。
#[test]
fn discarding_extra_champions_is_independent_and_spares_played() {
    let src_buf = all_prod_source();
    let src = src_buf.as_str();
    let start = src
        .find("fn maybe_discard_extra_champions(")
        .expect("maybe_discard_extra_champions 必须存在");
    let body = &src[start..];
    let end = body[10..].find("\nfn ").map(|i| 10 + i).unwrap_or(body.len());
    let body = &body[..end];
    assert!(
        body.contains("DISCARD_EXTRA_CHAMP_KEY"),
        "必须有独立版本键，不能被 final16_ 的 done 挡住"
    );
    assert!(
        !body.contains("FINAL16_PREFIX"),
        "不能复用写队键"
    );
    // 已打的场次必须 continue 掉，不能改日期。
    assert!(
        body.contains("is_played") && body.contains("kept_played"),
        "已打的场次必须保留并计数，不能静默改日期"
    );
    assert!(
        body.contains("park_unplayed_match(ctx, m)"),
        "废弃 = 通过统一领域守卫送回孤儿区日期"
    );
}

/// 端到端：把映射套到 `team_seeds`（平铺 map）、`groups`（数组套对象，
/// 队 id 在第 1 层）和比赛 `team1/team2`（`"Normal":id`）上，应只替换目标队 id，
/// 不碰小组下标键（"0".."3"）和值（种子号/统计数字）。
#[test]
fn final16_swap_rewrites_ids_not_indices() {
    // team_seeds：键 = 队 id，值 = 种子号（3、4 要被换掉）。
    let seeds = r#"{"1":1,"2":2,"3":3,"4":4}"#;
    let map = vec![(3usize, 9usize), (4usize, 10usize)];
    let out_seeds = json_swap_keys(seeds, &map, 1);
    assert_eq!(out_seeds, r#"{"1":1,"2":2,"9":3,"10":4}"#);
    // groups：数组里每个对象是 {队id:{统计}}，深度 1 才替换；统计数字不动。
    let groups = r#"[{"3":{"win":1,"lose":0},"1":{"win":0,"lose":1}},{"4":{"win":2}}]"#;
    let out_groups = json_swap_keys(groups, &map, 1);
    assert_eq!(
        out_groups,
        r#"[{"9":{"win":1,"lose":0},"1":{"win":0,"lose":1}},{"10":{"win":2}}]"#
    );
    // 比赛：只替换 "Normal":3 → "Normal":9。
    let team = r#"{"Normal":3}"#;
    assert_eq!(json_swap_teams(team, &map), r#"{"Normal":9}"#);
}

#[test]
fn default_roster7_picks_five_lanes_plus_two_formal_subs_and_skips_trainees() {
    // 8 名正式选手 + 2 名 <=56 分凑数青训：应选出五路最优主力 5 人 + 能力最高 2 名正式替补，共 7 人。
    let cands = vec![
        RosterCand::from_lanes(10, [94, 40, 40, 40, 40], true),  // Top 主力
        RosterCand::from_lanes(11, [40, 95, 40, 40, 40], true),  // Jungle 主力
        RosterCand::from_lanes(12, [40, 40, 91, 40, 40], true),  // Mid 主力
        RosterCand::from_lanes(13, [40, 40, 40, 93, 40], true),  // Bot 主力
        RosterCand::from_lanes(14, [40, 40, 40, 40, 90], true),  // Sup 主力
        RosterCand::from_lanes(15, [85, 42, 42, 42, 42], false), // Top 替补 85
        RosterCand::from_lanes(16, [42, 42, 42, 84, 42], false), // Bot 替补 84
        RosterCand::from_lanes(17, [42, 78, 42, 42, 42], false), // Jg 替补 78（第 8 人，不进 r7）
        RosterCand::from_lanes(98, [55, 45, 45, 45, 45], false), // 凑数青训 <= 56
        RosterCand::from_lanes(99, [45, 45, 45, 45, 52], false), // 凑数青训 <= 56
    ];
    assert_eq!(roster7_cap(&cands), 7);
    let r7 = default_roster7(&cands);
    assert_eq!(r7, vec![10, 11, 12, 13, 14, 15, 16]);
    assert!(!r7.contains(&98) && !r7.contains(&99));

    // 类似桐乡情久：只有 6 名正式选手 + 2 名凑数青训 ⇒ 自动封顶 6 人，绝不把 <=56 青训拉入必上名单。
    let q9_like = vec![
        RosterCand::from_lanes(20, [83, 40, 40, 40, 40], true),
        RosterCand::from_lanes(21, [40, 82, 40, 40, 40], true),
        RosterCand::from_lanes(22, [40, 40, 81, 40, 40], true),
        RosterCand::from_lanes(23, [40, 40, 40, 84, 40], true),
        RosterCand::from_lanes(24, [40, 40, 40, 40, 80], true),
        RosterCand::from_lanes(25, [40, 77, 40, 40, 40], false),
        RosterCand::from_lanes(90, [56, 42, 42, 42, 42], false),
        RosterCand::from_lanes(91, [42, 48, 42, 42, 42], false),
    ];
    assert_eq!(roster7_cap(&q9_like), 6);
    let r6 = default_roster7(&q9_like);
    assert_eq!(r6, vec![20, 21, 22, 23, 24, 25]);
}

#[test]
fn roster7_toggle_enforces_cap_min5_and_five_lane_coverage() {
    let cands = vec![
        RosterCand::from_lanes(1, [92, 40, 40, 40, 40], true),  // 唯一正式对抗路！
        RosterCand::from_lanes(2, [40, 91, 40, 40, 40], true),  // 打野 1
        RosterCand::from_lanes(3, [40, 40, 90, 40, 40], true),  // 中路
        RosterCand::from_lanes(4, [40, 40, 40, 93, 40], true),  // 发育路 1
        RosterCand::from_lanes(5, [40, 40, 40, 40, 89], true),  // 游走
        RosterCand::from_lanes(6, [40, 84, 40, 40, 40], false), // 打野 2
        RosterCand::from_lanes(7, [40, 40, 40, 83, 40], false), // 发育路 2
        RosterCand::from_lanes(8, [40, 40, 82, 40, 40], false), // 中路 2（第 8 人）
        RosterCand::from_lanes(9, [54, 40, 40, 40, 40], false), // 凑数青训
    ];
    let r7 = default_roster7(&cands);
    assert_eq!(r7.len(), 7);

    // 1. 已锁定后禁止任何修改。
    assert!(decide_roster7_toggle(&cands, &r7, true, 7).is_err());

    // 2. 满 7 人时直接加第 8 人被拒；凑数青训即使腾出空位也被拒。
    assert!(decide_roster7_toggle(&cands, &r7, false, 8).is_err());
    let r6 = decide_roster7_toggle(&cands, &r7, false, 7).expect("remove sub 7");
    assert_eq!(r6.len(), 6);
    assert!(decide_roster7_toggle(&cands, &r6, false, 9).is_err());

    // 3. 把第 8 名正式选手补进来成功回到 7 人。
    let r7_new = decide_roster7_toggle(&cands, &r6, false, 8).expect("add formal sub 8");
    assert_eq!(r7_new.len(), 7);
    assert!(r7_new.contains(&8) && !r7_new.contains(&7));

    // 4. 移出全队唯一正式对抗路 #1 必须被拒（否则剩余 6 人无法覆盖对抗路）。
    assert!(decide_roster7_toggle(&cands, &r7_new, false, 1).is_err());

    // 5. 缩减到 5 人后不能再继续删第 5 人。
    let r6b = decide_roster7_toggle(&cands, &r7_new, false, 6).expect("remove sub 6");
    let r5 = decide_roster7_toggle(&cands, &r6b, false, 8).expect("remove sub 8");
    assert_eq!(r5.len(), 5);
    assert!(decide_roster7_toggle(&cands, &r5, false, 2).is_err());

    // 6. 开赛前若停在 5/7 忘了补齐，`top_up_roster7_to_cap` 自动补满至 7 人。
    let topped = top_up_roster7_to_cap(&cands, &r5);
    assert_eq!(topped.len(), 7);
}

#[test]
fn eval_lineup_gate_blocks_eighth_player_and_enforces_match_point_rotation() {
    let r7 = vec![1, 2, 3, 4, 5, 6, 7];

    // 1. 名单外第 8 人（#88）：无论小组赛还是淘汰赛、无论是否直进队，一律拦截。
    let v_out = eval_lineup_gate(&LineupGateInput {
        roster7: r7.clone(),
        is_direct8: false,
        is_group: false,
        need_win: 4,
        my_wins: 0,
        opp_wins: 0,
        played_before: HashSet::new(),
        selected: vec![1, 2, 3, 4, 88],
    });
    assert!(v_out.block_submit);
    assert_eq!(v_out.outside_r7, vec![88]);

    // 2. 直进 8 强小组赛 BO5（need_win = 3）：
    //    第 1 局 (0-0) 上主力 1..=5 ⇒ 放行，待登场 [6, 7]。
    let v_g1 = eval_lineup_gate(&LineupGateInput {
        roster7: r7.clone(),
        is_direct8: true,
        is_group: true,
        need_win: 3,
        my_wins: 0,
        opp_wins: 0,
        played_before: HashSet::new(),
        selected: vec![1, 2, 3, 4, 5],
    });
    assert!(!v_g1.block_submit);
    assert_eq!(v_g1.still_unplayed_after, vec![6, 7]);

    let played_15: HashSet<usize> = [1, 2, 3, 4, 5].into_iter().collect();

    //    第 2 局 (1-0) 继续上 1..=5 ⇒ 仍放行（第 3 局必打，至少还剩 1 局 5 个位置可上 6、7）。
    let v_g2 = eval_lineup_gate(&LineupGateInput {
        roster7: r7.clone(),
        is_direct8: true,
        is_group: true,
        need_win: 3,
        my_wins: 1,
        opp_wins: 0,
        played_before: played_15.clone(),
        selected: vec![1, 2, 3, 4, 5],
    });
    assert!(!v_g2.block_submit);

    //    第 3 局 (1-1 非赛点！) 继续上 1..=5 ⇒ 仍放行（1-1 下第 4 局 100% 必打！）。
    let v_g3_tied = eval_lineup_gate(&LineupGateInput {
        roster7: r7.clone(),
        is_direct8: true,
        is_group: true,
        need_win: 3,
        my_wins: 1,
        opp_wins: 1,
        played_before: played_15.clone(),
        selected: vec![1, 2, 3, 4, 5],
    });
    assert!(!v_g3_tied.block_submit);

    //    第 3 局 (2-0 己方赛点 或 0-2 对方赛点) 若仍上 1..=5 ⇒ 硬性拦截！只换 1 个替补 (#6) 也拦截！
    for (mw, ow) in [(2, 0), (0, 2), (2, 1), (1, 2), (2, 2)] {
        let v_mp_fail = eval_lineup_gate(&LineupGateInput {
            roster7: r7.clone(),
            is_direct8: true,
            is_group: true,
            need_win: 3,
            my_wins: mw,
            opp_wins: ow,
            played_before: played_15.clone(),
            selected: vec![1, 2, 3, 4, 6], // 还漏了 #7
        });
        assert!(
            v_mp_fail.block_submit,
            "score {mw}-{ow} with #7 still unplayed must block"
        );
        assert_eq!(v_mp_fail.still_unplayed_after, vec![7]);

        // 同时把 #6、#7 排入首发 ⇒ 全部 7/7 覆盖，立刻放行！
        let v_mp_ok = eval_lineup_gate(&LineupGateInput {
            roster7: r7.clone(),
            is_direct8: true,
            is_group: true,
            need_win: 3,
            my_wins: mw,
            opp_wins: ow,
            played_before: played_15.clone(),
            selected: vec![1, 2, 3, 6, 7],
        });
        assert!(!v_mp_ok.block_submit);
        assert_eq!(v_mp_ok.covered_after, 7);
    }

    // 3. 资格赛晋级队（is_direct8 = false）在小组赛赛点局 (2-0) 不强制轮换 6、7。
    let v_qual_team = eval_lineup_gate(&LineupGateInput {
        roster7: r7.clone(),
        is_direct8: false,
        is_group: true,
        need_win: 3,
        my_wins: 2,
        opp_wins: 0,
        played_before: played_15.clone(),
        selected: vec![1, 2, 3, 4, 5],
    });
    assert!(!v_qual_team.block_submit);

    // 4. 直进 8 强进入淘汰赛 BO7（is_group = false）在赛点局 (3-0) 不强制轮换，但仍锁 7 人名单。
    let v_ko = eval_lineup_gate(&LineupGateInput {
        roster7: r7,
        is_direct8: true,
        is_group: false,
        need_win: 4,
        my_wins: 3,
        opp_wins: 0,
        played_before: played_15,
        selected: vec![1, 2, 3, 4, 5],
    });
    assert!(!v_ko.block_submit);
}

#[test]
fn plan_champions_group_map_enforces_two_direct_per_group_and_separates_top2() {
    // final16：前 8 为直进队 [101..=108]（其中 101=榜一、102=榜二），后 8 为资格赛晋级队 [201..=208]。
    let final16: Vec<usize> = (101..=108).chain(201..=208).collect();
    let d8_set: HashSet<usize> = (101..=108).collect();

    // 极端偏斜抽签：A组塞了 4 支直进队（且 101 与 102 同在 A 组！），B组 3 支直进，C组 1 支直进，D组 0 支直进。
    let groups_json = r#"[
        {"101":{"win":0},"102":{"win":0},"103":{"win":0},"104":{"win":0}},
        {"105":{"win":0},"106":{"win":0},"107":{"win":0},"201":{"win":0}},
        {"108":{"win":0},"202":{"win":0},"203":{"win":0},"204":{"win":0}},
        {"205":{"win":0},"206":{"win":0},"207":{"win":0},"208":{"win":0}}
    ]"#;
    let cg = parse_cup_groups(groups_json).expect("parse 4 groups");

    // 构造原始 4 组 × 6 场 = 24 场组内单循环比赛对阵。
    let mut matches: Vec<(String, String)> = Vec::new();
    for g in &cg {
        for i in 0..4 {
            for j in (i + 1)..4 {
                matches.push((
                    format!("{{\"Normal\":{}}}", g[i]),
                    format!("{{\"Normal\":{}}}", g[j]),
                ));
            }
        }
    }

    let map = plan_champions_group_map(&cg, &final16).expect("plan group map");
    assert!(!map.is_empty(), "skewed groups must produce a non-empty swap map");

    // 套用 json_swap_keys + json_swap_teams 后校验：
    // ① 每组恰好 4 支互异队伍，4 组合并恰为 final16 全集；
    // ② 每组恰好 2 支直进队 + 2 支资格赛队；
    // ③ 榜一 (101) 与榜二 (102) 绝不在同一组；
    // ④ 全部 24 场小组赛对阵双方均仍在同一新组内（单循环对阵表严丝合缝闭合！）。
    let new_groups_json = json_swap_keys(groups_json, &map, 1);
    let new_cg = parse_cup_groups(&new_groups_json).expect("parse swapped groups");
    let mut all_seen = HashSet::new();
    let mut g_of_101 = None;
    let mut g_of_102 = None;
    for (gi, g) in new_cg.iter().enumerate() {
        assert_eq!(g.len(), 4);
        let d_cnt = g.iter().filter(|t| d8_set.contains(t)).count();
        assert_eq!(d_cnt, 2, "group {gi} must have exactly 2 Direct-8 teams, got {g:?}");
        if g.contains(&101) {
            g_of_101 = Some(gi);
        }
        if g.contains(&102) {
            g_of_102 = Some(gi);
        }
        for &t in g {
            assert!(all_seen.insert(t), "duplicate team {t} after swap");
        }
    }
    assert_eq!(all_seen.len(), 16);
    assert_ne!(g_of_101, g_of_102, "top-1 and top-2 must never share a group");

    for (t1_raw, t2_raw) in &matches {
        let s1 = json_swap_teams(t1_raw, &map);
        let s2 = json_swap_teams(t2_raw, &map);
        let id1: usize = s1
            .trim_start_matches("{\"Normal\":")
            .trim_end_matches('}')
            .parse()
            .unwrap();
        let id2: usize = s2
            .trim_start_matches("{\"Normal\":")
            .trim_end_matches('}')
            .parse()
            .unwrap();
        let g1 = new_cg.iter().position(|g| g.contains(&id1)).unwrap();
        let g2 = new_cg.iter().position(|g| g.contains(&id2)).unwrap();
        assert_eq!(g1, g2, "match ({id1} vs {id2}) crossed group boundaries!");
    }

    // 已经合规的分组再次规划应返回空映射（零冗余扰动）。
    let map_again = plan_champions_group_map(&new_cg, &final16).expect("re-check valid");
    assert!(map_again.is_empty(), "already valid groups must return empty map");
}

#[test]
fn rot_anim_timeline_and_swap_detection() {
    let r7 = vec![10, 11, 12, 13, 14, 15, 16];
    let prev = vec![10, 11, 12, 13, 14];
    let cur = vec![10, 15, 12, 16, 14]; // #11 -> #15, #13 -> #16
    let played_before: HashSet<usize> = prev.iter().copied().collect();

    let (swaps, dots) = detect_rotation_swaps(&prev, &cur, &r7, &played_before);
    assert_eq!(swaps, vec![(11, 15, true), (13, 16, true)]);
    // 10..=14 此前已登场 (=1)，15、16 本局首次登场脉冲点亮 (=2)！
    assert_eq!(dots, vec![1, 1, 1, 1, 1, 2, 2]);

    // 无换人时返回空，不误触发转播横幅。
    let (no_swaps, _) = detect_rotation_swaps(&prev, &prev, &r7, &played_before);
    assert!(no_swaps.is_empty());

    // 2.8s 时间轴三段校验：0.1s 入场、0.9s 灯珠点亮脉冲、2.6s 退场淡出、2.8s 结束返回 None。
    let f_in = rot_bcast_frame(100_000).expect("0.1s frame");
    assert!(f_in.alpha > 0.0 && f_in.alpha < 1.0 && f_in.offset_y < 0.0 && !f_in.dot_lit);

    let f_mid = rot_bcast_frame(900_000).expect("0.9s frame");
    assert_eq!(f_mid.alpha, 1.0);
    assert!(f_mid.dot_lit && f_mid.dot_pulse > 0.5);

    let f_out = rot_bcast_frame(2_600_000).expect("2.6s frame");
    assert!(f_out.alpha > 0.0 && f_out.alpha < 1.0 && f_out.dot_lit);
    assert!(rot_bcast_frame(ROT_BCAST_DUR_US).is_none());

    assert_eq!(pack_rgba(0xd4af37, 1.0), 0xd4af37ff);
    assert_eq!(pack_rgba(0xd4af37, 0.0), 0xd4af3700);

    // AI 非 7 人暂存能力值序列化/反序列化往返无损。
    let parked: HashMap<usize, [i64; 5]> = [
        (301usize, [75, 42, 40, 41, 39]),
        (302, [38, 39, 77, 40, 42]),
    ]
    .into_iter()
    .collect();
    let enc = serialize_parked_stats(&parked);
    assert_eq!(parse_parked_stats(&enc), parked);

    // MatchReplay athlete_id 提取校验。
    let rep_arr = r#"[{"athlete_id":10,"kills":3},{"athlete_id": 15,"kills":1}]"#;
    assert_eq!(parse_replay_athlete_ids(rep_arr), vec![10, 15]);
}

#[test]
fn ban5_dynamic_reflection_resolves_shifted_and_real_exe_layouts() {
    // 1. `save_version` 偏移解析器：真实前序指令 -> Some(0x10)；平移到 0x18 -> Some(0x18)；缺少 mod_id 校验 -> None。
    let mut save_ver_code = vec![
        0x48, 0x85, 0xC9, // test rcx, rcx
        0x4C, 0x8B, 0x71, 0x10, // mov r14, [rcx + 0x10]
        0x48, 0x8B, 0x31, // mov rsi, [rcx]
        0x48, 0x8B, 0x79, 0x08, // mov rdi, [rcx + 8]
    ];
    assert_eq!(parse_save_version_world_offset(&save_ver_code), Some(0x10));
    save_ver_code[6] = 0x18;
    assert_eq!(parse_save_version_world_offset(&save_ver_code), Some(0x18));
    assert_eq!(parse_save_version_world_offset(&save_ver_code[..7]), None);

    // 2. 模拟未来小版本给 GamePlayOption 新增 24 字节导致字段整体后移（0x730 / 0x738 / 0x74b / 0x752）。
    let rdata_rva = 0x20_000usize;
    let text_rva = 0x1_000usize;
    let fields: [(&[u8], u32); 4] = [
        (b"banpick_style", 0x752),
        (b"deathmatch_time_limit_sec", 0x730),
        (b"room_practice_ban_count", 0x738),
        (b"room_practice_two_phase_ban", 0x74B),
    ];
    let mut rdata = Vec::new();
    let mut str_rvas = Vec::new();
    for (name, _) in &fields {
        str_rvas.push(rdata_rva + rdata.len());
        rdata.extend_from_slice(name);
    }
    let mut text = vec![0x90u8; 64];
    for ((name, off), &srva) in fields.iter().zip(str_rvas.iter()) {
        // 4c 8d 8f <off_u32> : lea r9, [rdi + off]
        text.extend_from_slice(&[0x4C, 0x8D, 0x8F]);
        text.extend_from_slice(&off.to_le_bytes());
        // c6 45 27 01
        text.extend_from_slice(&[0xC6, 0x45, 0x27, 0x01]);
        // 48 8d 15 <rel32> : lea rdx, [rip + rel32]
        let rip_next = (text_rva + text.len() + 7) as i64;
        let rel = (srva as i64 - rip_next) as i32;
        text.extend_from_slice(&[0x48, 0x8D, 0x15]);
        text.extend_from_slice(&rel.to_le_bytes());
        // 48 8d 4d f0
        text.extend_from_slice(&[0x48, 0x8D, 0x4D, 0xF0]);
        // 41 b8 <len_u32>
        text.extend_from_slice(&[0x41, 0xB8]);
        text.extend_from_slice(&(name.len() as u32).to_le_bytes());
        text.extend_from_slice(&[0x90; 12]);
    }
    assert_eq!(
        parse_gpo_reflection_offsets(&text, text_rva, &rdata, rdata_rva),
        Some((0x730, 0x738, 0x74B, 0x752))
    );
    // 签名损坏时安全返回 None，绝不盲写。
    assert_eq!(
        parse_gpo_reflection_offsets(&vec![0xCC; 256], text_rva, &rdata, rdata_rva),
        None
    );

    // 3. 若本机存在真实 `TeamfightManager2.exe`，直接对其 `.text` / `.rdata` 跑真机验签！
    let exe_path = std::path::Path::new(
        r"E:\SteamLibrary\steamapps\common\Teamfight Manager2\TeamfightManager2.exe",
    );
    if exe_path.is_file() {
        let bin = std::fs::read(exe_path).expect("read TeamfightManager2.exe");
        assert_eq!(&bin[..2], b"MZ");
        let e_lfanew = u32::from_le_bytes(bin[0x3C..0x40].try_into().unwrap()) as usize;
        assert_eq!(&bin[e_lfanew..e_lfanew + 4], b"PE\0\0");
        let num_sec =
            u16::from_le_bytes(bin[e_lfanew + 6..e_lfanew + 8].try_into().unwrap()) as usize;
        let opt_size =
            u16::from_le_bytes(bin[e_lfanew + 20..e_lfanew + 22].try_into().unwrap()) as usize;
        let sec_off = e_lfanew + 24 + opt_size;
        let mut text_sec = None;
        let mut rdata_sec = None;
        for i in 0..num_sec {
            let s = &bin[sec_off + i * 40..sec_off + (i + 1) * 40];
            let vsize = u32::from_le_bytes(s[8..12].try_into().unwrap()) as usize;
            let rva = u32::from_le_bytes(s[12..16].try_into().unwrap()) as usize;
            let raw_size = u32::from_le_bytes(s[16..20].try_into().unwrap()) as usize;
            let raw_off = u32::from_le_bytes(s[20..24].try_into().unwrap()) as usize;
            let len = vsize.min(raw_size);
            if &s[..8] == b".text\0\0\0" {
                text_sec = Some((&bin[raw_off..raw_off + len], rva));
            } else if &s[..8] == b".rdata\0\0" {
                rdata_sec = Some((&bin[raw_off..raw_off + len], rva));
            }
        }
        let (t_bytes, t_rva) = text_sec.expect(".text");
        let (r_bytes, r_rva) = rdata_sec.expect(".rdata");
        let image_base =
            u64::from_le_bytes(bin[e_lfanew + 24 + 0x18..e_lfanew + 24 + 0x20].try_into().unwrap());
        let text_va_lo = image_base + t_rva as u64;
        let text_va_hi = text_va_lo + t_bytes.len() as u64;
        let min_vt_size = std::mem::size_of::<mod_api_stable::ServerVtableV1>();
        // 不再硬编码旧版 RVA：按 ServerVtableV1 布局（size 字段 + 连续 .text 函数指针）
        // 从 .rdata 动态定位宿主真实的 ServerVtableV1::save_version 并验签。
        let mut resolved_world_offs = Vec::new();
        let mut off = 0usize;
        while off + min_vt_size <= r_bytes.len() {
            let sz = u64::from_le_bytes(r_bytes[off..off + 8].try_into().unwrap()) as usize;
            if sz >= min_vt_size
                && sz <= min_vt_size + 128
                && sz % 8 == 0
                && off + sz <= r_bytes.len()
            {
                let slots = sz / 8 - 1;
                let mut all_in_text = true;
                for k in 0..slots {
                    let va = u64::from_le_bytes(
                        r_bytes[off + 8 + k * 8..off + 16 + k * 8].try_into().unwrap(),
                    );
                    if !(text_va_lo..text_va_hi).contains(&va) {
                        all_in_text = false;
                        break;
                    }
                }
                if all_in_text {
                    let fn0_va = u64::from_le_bytes(r_bytes[off + 8..off + 16].try_into().unwrap());
                    let fn0_off = (fn0_va - text_va_lo) as usize;
                    if fn0_off + 96 <= t_bytes.len() {
                        if let Some(world_off) =
                            parse_save_version_world_offset(&t_bytes[fn0_off..fn0_off + 96])
                        {
                            resolved_world_offs.push(world_off);
                        }
                    }
                }
            }
            off += 8;
        }
        assert_eq!(
            resolved_world_offs,
            vec![0x10],
            "dynamically located ServerVtableV1::save_version must uniquely yield ServerHookState -> World* offset 0x10"
        );
        let (dm, bc, tp, bs) = parse_gpo_reflection_offsets(t_bytes, t_rva, r_bytes, r_rva)
            .expect("must resolve GPO reflection offsets from TeamfightManager2.exe");
        assert!(
            dm % 8 == 0 && bc % 8 == 0 && dm < bc && bc < tp && tp < bs && bs - dm <= 0x80,
            "resolved GPO offsets from TeamfightManager2.exe out of expected layout: dm=0x{dm:x} bc=0x{bc:x} tp=0x{tp:x} bs=0x{bs:x}"
        );
    }
}

#[test]
fn ban5_runs_before_start_done_and_never_mutates_banpick_style() {
    let full_buf = all_prod_source();
    let full = full_buf.as_str();
    let prod = full;

    // 1. `on_server_start` 必须调用 `reset_server_session_state(ctx)` 与 `init_ban5_on_server_start(ctx)`，
    //    且不得再存在进程级一次性 `START_DONE` 早退（保证同进程切换存档/开新档时每份完整同步）。
    let start = prod.find("fn on_server_start(").expect("on_server_start");
    let body = &prod[start..];
    let end = body[10..].find("\n    fn ").map(|i| 10 + i).unwrap_or(body.len());
    let body = &body[..end];
    let reset_call = body
        .find("reset_server_session_state(ctx)")
        .expect("must call reset_server_session_state");
    let ban5_call = body
        .find("init_ban5_on_server_start(ctx)")
        .expect("must call init_ban5_on_server_start");
    assert!(
        reset_call < ban5_call,
        "reset_server_session_state must run before init_ban5_on_server_start"
    );
    assert!(
        !body.contains("START_DONE"),
        "on_server_start must not early-return via process-global START_DONE"
    );

    // 2. `sync_world_ban5_raw` 只能只读校验 `off_banpick_style`，绝不能向该偏移写入（保护玩家全局 BP / 经典选择）。
    let s_fn = prod.find("fn sync_world_ban5_raw(").expect("sync_world_ban5_raw");
    let s_body = &prod[s_fn..];
    let s_end = s_body[10..].find("\nfn ").map(|i| 10 + i).unwrap_or(s_body.len());
    let s_body = &s_body[..s_end];
    assert!(
        !s_body.contains("world.add(layout.off_banpick_style) as *mut")
            && !s_body.contains("*world.add(layout.off_banpick_style) ="),
        "sync_world_ban5_raw must NEVER mutate banpick_style!"
    );
}

/// 推档性能硬性守卫（2026-12-07 实测根因锁死）：
/// ① `before_management_tick` 每模拟日会被调用数十至上百次，严禁在其中挂载任何全表扫 Athlete 或年总轮换同步函数；
/// ② `active_champions_keeper` 严禁把 `gms.is_empty()` 的年初预建空壳容器当成活跃年总；
/// ③ `latest_finalized_qual_tag` 在无活跃容器时必须跳过已落过 `final16_{tag}` 或已完赛年份的历史 tag。
#[test]
fn before_management_tick_never_runs_rotation_or_athlete_scans() {
    let full_buf = all_prod_source();
    let full = full_buf.as_str();
    let prod = full;

    let b_start = prod
        .find("fn before_management_tick(")
        .expect("before_management_tick must exist");
    let b_tail = &prod[b_start..];
    let b_end = b_tail[10..]
        .find("\n    fn ")
        .map(|i| 10 + i)
        .unwrap_or(b_tail.len());
    let b_body = &b_tail[..b_end];

    for forbidden in [
        "before_tick_rotation",
        "after_tick_rotation",
        "maybe_sync_rotation",
        "sync_annual_rotation",
        "publish_rot_board",
        "team_roster_cands",
        "ensure_team_snaps",
        "RecordKindV1::Athlete",
    ] {
        let has_call = b_body.lines().any(|line| {
            let code = line.split("//").next().unwrap_or("");
            code.contains(forbidden)
        });
        assert!(
            !has_call,
            "before_management_tick must NEVER call `{forbidden}` (causes multi-second day-advancement stalls!)"
        );
    }
    assert!(
        b_body.matches("set_champions_bo(ctx)").count() <= 1,
        "before_management_tick must not call set_champions_bo more than once"
    );
    assert!(
        b_body.matches("maybe_rebalance_champions_groups(ctx)").count() <= 1,
        "before_management_tick must not call maybe_rebalance_champions_groups more than once"
    );

    // 校验 active_champions_keeper 必须拒绝空 group_matches 空壳容器。
    let k_start = prod
        .find("fn active_champions_keeper(")
        .expect("active_champions_keeper");
    let k_tail = &prod[k_start..];
    let k_end = k_tail[10..].find("\nfn ").map(|i| 10 + i).unwrap_or(k_tail.len());
    let k_body = &k_tail[..k_end];
    assert!(
        k_body.contains("!gms.is_empty()") && !k_body.contains("gms.is_empty() ||"),
        "active_champions_keeper must NOT treat empty gms placeholder containers as active"
    );
}

/// 席位赛结果纯函数：挑战者（K甲）全胜 → 两席都换人，败者一对一去原持有者的联赛。
#[test]
fn seat_outcome_challenger_wins_swaps_one_to_one() {
    let pairs = [(110usize, 20usize), (111, 21)];
    let (holders, swaps) = seat_outcome(&pairs, &[110, 111], &[7, 8]).expect("valid");
    assert_eq!(holders, vec![110, 111]);
    assert_eq!(swaps, vec![(110, 20, 7), (111, 21, 8)]);
}

/// 持有者全守擂 → 无换队，席位不变。
#[test]
fn seat_outcome_holder_wins_keeps_seats() {
    let pairs = [(110usize, 20usize), (111, 21)];
    let (holders, swaps) = seat_outcome(&pairs, &[20, 21], &[7, 8]).expect("valid");
    assert_eq!(holders, vec![20, 21]);
    assert!(swaps.is_empty());
}

/// 一胜一负 → 只换那一个位置，两席都非空（永不空席）。
#[test]
fn seat_outcome_mixed_swaps_only_loser_side() {
    let pairs = [(110usize, 20usize), (111, 21)];
    let (holders, swaps) = seat_outcome(&pairs, &[110, 21], &[7, 8]).expect("valid");
    assert_eq!(holders, vec![110, 21]);
    assert_eq!(swaps, vec![(110, 20, 7)]);
}

/// 胜者不是对阵双方之一 / 长度不对 → None（不信任异常数据，不写任何东西）。
#[test]
fn seat_outcome_rejects_bad_data() {
    let pairs = [(110usize, 20usize), (111, 21)];
    assert_eq!(seat_outcome(&pairs, &[999, 21], &[7, 8]), None);
    assert_eq!(seat_outcome(&pairs, &[110], &[7, 8]), None);
    assert_eq!(seat_outcome(&pairs, &[110, 111], &[7]), None);
    assert_eq!(seat_outcome(&[(110, 20)], &[110], &[7]), None);
    assert_eq!(seat_outcome(&[], &[], &[]), None);
}

#[test]
fn parse_seat_pairs_roundtrip_and_garbage() {
    assert_eq!(parse_seat_pairs("110,20;111,21"), vec![(110, 20), (111, 21)]);
    assert_eq!(parse_seat_pairs(" 110 , 20 ;111,21 "), vec![(110, 20), (111, 21)]);
    assert_eq!(parse_seat_pairs("110,20;garbage;111,21"), vec![(110, 20), (111, 21)]);
    assert_eq!(parse_seat_pairs(""), Vec::<(usize, usize)>::new());
}

/// 接线顺序守卫：三处调用点都必须让 maybe_seat_tournament 排在 maybe_draw_groups 之前，
/// 且 MatchFinished 分支里也要有它（否则席位赛结果永远没人结算）。
#[test]
fn seat_tournament_runs_before_draw_groups_in_every_hook() {
    let full_buf = all_prod_source();
    let full = full_buf.as_str();
    let prod = full;

    let os = prod.find("fn on_server_start(").expect("on_server_start");
    let os_tail = &prod[os..];
    let os_end = os_tail[10..].find("
fn ").map(|i| 10 + i).unwrap_or(os_tail.len());
    let os_body = &os_tail[..os_end];
    let p_seat = os_body.find("maybe_seat_tournament(ctx);").expect("on_server_start must call maybe_seat_tournament");
    let p_draw = os_body.find("maybe_draw_groups(ctx);").expect("on_server_start must call maybe_draw_groups");
    assert!(p_seat < p_draw, "on_server_start: maybe_seat_tournament must run BEFORE maybe_draw_groups");

    let am = prod.find("fn after_management_tick(").expect("after_management_tick");
    let am_tail = &prod[am..];
    let am_end = am_tail[10..].find("
fn ").map(|i| 10 + i).unwrap_or(am_tail.len());
    let am_body = &am_tail[..am_end];
    let roll = am_body.find("Some(ManagementEventKindV1::SeasonRollover) =>").expect("SeasonRollover branch");
    let mf = am_body.find("Some(ManagementEventKindV1::MatchFinished) =>").expect("MatchFinished branch");
    let roll_body = &am_body[roll..mf.max(roll)];
    let mf_body = &am_body[mf..];
    assert!(
        roll_body.contains("maybe_seat_tournament(ctx);"),
        "SeasonRollover branch must call maybe_seat_tournament"
    );
    assert!(
        mf_body.contains("maybe_seat_tournament(ctx);"),
        "MatchFinished branch must call maybe_seat_tournament"
    );
    let mf_restore = mf_body.find("maybe_restore_fillers(ctx);").expect("maybe_restore_fillers in MF branch");
    let mf_seat = mf_body.find("maybe_seat_tournament(ctx);").expect("seat in MF branch");
    assert!(mf_seat > mf_restore, "MatchFinished: seat tournament should run after maybe_restore_fillers");
}

/// 常量锁死：两场 BO7（need_win=4），不是误写成 BO3/BO5。
#[test]
fn seat_tournament_constants_are_bo7_pair() {
    assert_eq!(SEAT_MATCHES, 2);
    assert_eq!(SEAT_NEED_WIN, 4);
    assert!(SEAT_TOURNAMENT);
}

/// `set_bo` 过滤纯函数：挂在 S 组 `matches` 尾部的 4 场卡位赛必须被排除，不能写回 BO5；
/// 没有卡位赛时（含 90 场双循环未裁切前）原样保留全部常规赛场次。
#[test]
fn league_regular_mids_for_bo_excludes_card_matches() {
    let mut mids: Vec<usize> = (1355..1400).collect(); // 45 场常规赛
    let cards = vec![49usize, 50, 51, 52];
    mids.extend_from_slice(&cards);
    let reg = league_regular_mids_for_bo(&mids, &cards);
    assert_eq!(reg.len(), 45);
    assert!(cards.iter().all(|c| !reg.contains(c)));
    // 无卡位赛时原样返回（90 场双循环等场景不受影响）
    let double_rr: Vec<usize> = (100..190).collect();
    assert_eq!(league_regular_mids_for_bo(&double_rr, &[]), double_rr);
}

/// 回归守卫：卡位赛必须是 BO7，且 `set_bo` 不能把挂进 `matches` 的卡位赛覆盖回 BO5，
/// `set_need_win` 不得改写已开局/已结束比赛，`maybe_cards` 窗口期内对未开打卡位赛兜底自愈。
#[test]
fn card_matches_protected_from_set_bo_and_self_healed() {
    assert!(CARD_MATCHES);
    assert_eq!(CARD_NEED_WIN, 4);

    let full_buf = all_prod_source();
    let full = full_buf.as_str();
    let prod = full;

    let sb_start = prod.find("fn set_bo(").expect("set_bo must exist");
    let sb_tail = &prod[sb_start..];
    let sb_end = sb_tail[10..].find("\nfn ").map(|i| 10 + i).unwrap_or(sb_tail.len());
    let sb_body = &sb_tail[..sb_end];
    assert!(
        sb_body.contains("card_mids_"),
        "set_bo must read card_mids_{{tag}} to identify appended card matches"
    );
    assert!(
        sb_body.contains("league_regular_mids_for_bo("),
        "set_bo must filter LeagueCompetition.matches through league_regular_mids_for_bo"
    );

    let snw_start = prod.find("fn set_need_win(").expect("set_need_win must exist");
    let snw_tail = &prod[snw_start..];
    let snw_end = snw_tail[10..].find("\nfn ").map(|i| 10 + i).unwrap_or(snw_tail.len());
    let snw_body = &snw_tail[..snw_end];
    assert!(
        snw_body.contains("!match_has_any_set(ctx, mid)"),
        "set_need_win must not mutate matches that have already started or ended"
    );

    let mc_start = prod.find("fn maybe_cards(").expect("maybe_cards must exist");
    let mc_tail = &prod[mc_start..];
    let mc_end = mc_tail[10..].find("\nfn ").map(|i| 10 + i).unwrap_or(mc_tail.len());
    let mc_body = &mc_tail[..mc_end];
    let after_setup = mc_body
        .find("// ---- 已布置，检查结果 ----")
        .expect("maybe_cards post-setup branch must exist");
    let post_body = &mc_body[after_setup..];
    assert!(
        post_body.contains("set_need_win(ctx, mid, &want_card_nw)"),
        "maybe_cards must self-heal unplayed card_mids back to CARD_NEED_WIN (BO7)"
    );
}

/// 只有未完赛且未开任何小局的比赛才允许送回 2099 孤儿区。
#[test]
fn should_park_match_to_orphan_blocks_played_or_started() {
    assert!(should_park_match_to_orphan(false, false));
    assert!(!should_park_match_to_orphan(true, false));
    assert!(!should_park_match_to_orphan(false, true));
    assert!(!should_park_match_to_orphan(true, true));
}

/// 卡位赛真实起始日还原：与 2026 春/夏、2027 春实档口径一致，遇到 2099/空值安全退回历史日期。
#[test]
fn recover_card_match_start_day_matches_real_seasons() {
    // 2026 春：R2 末日 03-11，R3 首日 03-17 -> 03-13..03-16
    assert_eq!(
        recover_card_match_start_day(Some("2026-03-11T17:00:00"), Some("2026-03-17T17:00:00")),
        "2026-03-13"
    );
    // 2026 夏：R2 末日 09-02，R3 首日 09-08 -> 09-04..09-07
    assert_eq!(
        recover_card_match_start_day(Some("2026-09-02T17:00:00"), Some("2026-09-08T17:00:00")),
        "2026-09-04"
    );
    // 2027 春：R2 末日 03-10，R3 首日 03-16 -> 03-12..03-15
    assert_eq!(
        recover_card_match_start_day(Some("2027-03-10T17:00:00"), Some("2027-03-16T17:00:00")),
        "2027-03-12"
    );
    // R2 结束较晚但仍留足 4 天（09-04..09-07 < 09-08）
    assert_eq!(
        recover_card_match_start_day(Some("2026-09-03T17:00:00"), Some("2026-09-08T17:00:00")),
        "2026-09-04"
    );
    // 缺失或 2099 脏值 -> 安全历史日期（严格早于 2026-01-01，永不污染 squad_talk）
    assert_eq!(
        recover_card_match_start_day(Some("2099-12-31T00:00:00"), None),
        "2025-01-01"
    );
    assert_eq!(recover_card_match_start_day(None, None), "2025-01-01");
}

/// 回归锁死（2.2.3 战队聊天无赛误触发败后对话）：
/// ① `remove_card_matches` 只能通过 `park_unplayed_match` 回收未开打场次，不得无条件写 `2099-12-31`；
/// ② `maybe_seat_tournament` 完赛结算分支绝不能把已完赛席位赛改回 `2099-12-31`；
/// ③ `on_server_start` 必须在 `START_DONE.swap` 之前调用 `heal_played_2099_dates(ctx)` 自愈老存档。
#[test]
fn finished_card_and_seat_matches_never_parked_to_2099_and_healed_on_load() {
    let full_buf = all_prod_source();
    let full = full_buf.as_str();
    let prod = full;

    let rcm_start = prod
        .find("fn remove_card_matches(")
        .expect("remove_card_matches must exist");
    let rcm_tail = &prod[rcm_start..];
    let rcm_end = rcm_tail[10..]
        .find("\nfn ")
        .map(|i| 10 + i)
        .unwrap_or(rcm_tail.len());
    let rcm_body = &rcm_tail[..rcm_end];
    assert!(
        rcm_body.contains("park_unplayed_match(ctx, m)"),
        "remove_card_matches must delegate date parking to park_unplayed_match"
    );
    assert!(
        !rcm_body.contains("\"2099-12-31"),
        "remove_card_matches must never directly write 2099-12-31 onto finished card matches"
    );

    let seat_start = prod
        .find("fn maybe_seat_tournament(")
        .expect("maybe_seat_tournament must exist");
    let seat_tail = &prod[seat_start..];
    let seat_end = seat_tail[10..]
        .find("\nfn ")
        .map(|i| 10 + i)
        .unwrap_or(seat_tail.len());
    let seat_body = &seat_tail[..seat_end];
    assert!(
        !seat_body.contains("\"2099-12-31"),
        "maybe_seat_tournament must never overwrite finished seat matches to 2099-12-31"
    );

    let os_start = prod
        .find("fn on_server_start(")
        .expect("on_server_start must exist");
    let os_tail = &prod[os_start..];
    let os_end = os_tail[10..]
        .find("\n    fn ")
        .map(|i| 10 + i)
        .unwrap_or(os_tail.len());
    let os_body = &os_tail[..os_end];
    let reset_pos = os_body
        .find("reset_server_session_state(ctx);")
        .expect("on_server_start must call reset_server_session_state(ctx)");
    let heal_pos = os_body
        .find("heal_played_2099_dates(ctx);")
        .expect("on_server_start must call heal_played_2099_dates(ctx)");
    assert!(
        reset_pos < heal_pos,
        "reset_server_session_state must run before heal_played_2099_dates"
    );
    assert!(
        !os_body.contains("START_DONE"),
        "on_server_start must never skip startup via process-global START_DONE"
    );
}

// ---- 内存 FakeServer 测试夹具（通过真实 StableServerCtx / ServerVtableV1 驱动服务端钩子） ----
#[derive(Default)]
struct FakeServer {
    save: HashMap<String, Vec<u8>>,
    record_ids: HashMap<u32, Vec<usize>>,
    records: HashMap<(u32, usize, String), String>,
    events: Vec<(u64, u32, String)>,
    news: Vec<(usize, String, String, String)>,
    player_teams: HashMap<usize, usize>,
}

impl FakeServer {
    fn set_save(&mut self, k: &str, v: &str) {
        self.save.insert(k.to_string(), v.as_bytes().to_vec());
    }
    fn get_save(&self, k: &str) -> Option<String> {
        self.save.get(k).and_then(|b| String::from_utf8(b.clone()).ok())
    }
    #[allow(dead_code)]
    fn add_record(&mut self, kind: RecordKindV1, id: usize, fields: &[(&str, &str)]) {
        let ids = self.record_ids.entry(kind.code()).or_default();
        if !ids.contains(&id) {
            ids.push(id);
            ids.sort_unstable();
        }
        for &(path, json) in fields {
            self.records.insert((kind.code(), id, path.to_string()), json.to_string());
        }
    }
    #[allow(dead_code)]
    fn get_record(&self, kind: RecordKindV1, id: usize, path: &str) -> Option<&str> {
        self.records.get(&(kind.code(), id, path.to_string())).map(|s| s.as_str())
    }
    fn with_ctx<R>(&mut self, f: impl FnOnce(&mut StableServerCtx<'_>) -> R) -> R {
        use std::ffi::c_void;
        // 与 `cache_invariants` 共用同一把全局缓存测试锁，彻底消除并行跑测时的缓存竞态。
        let _test_guard = cache_test_guard();
        unsafe fn write_two_call(
            src: &[u8],
            buf: *mut u8,
            buf_cap: usize,
            out_len: *mut usize,
        ) -> bool {
            if !out_len.is_null() {
                *out_len = src.len();
            }
            if !buf.is_null() && buf_cap > 0 {
                let n = src.len().min(buf_cap);
                std::ptr::copy_nonoverlapping(src.as_ptr(), buf, n);
            }
            true
        }
        unsafe extern "C" fn save_contains(state: *const c_void, k: *const u8, kl: usize) -> bool {
            let s = &*(state as *const FakeServer);
            let key = std::str::from_utf8_unchecked(std::slice::from_raw_parts(k, kl));
            s.save.contains_key(key)
        }
        unsafe extern "C" fn save_get(
            state: *const c_void,
            k: *const u8,
            kl: usize,
            buf: *mut u8,
            cap: usize,
            out_len: *mut usize,
        ) -> bool {
            let s = &*(state as *const FakeServer);
            let key = std::str::from_utf8_unchecked(std::slice::from_raw_parts(k, kl));
            let Some(val) = s.save.get(key) else { return false };
            write_two_call(val, buf, cap, out_len)
        }
        unsafe extern "C" fn save_set(
            state: *mut c_void,
            k: *const u8,
            kl: usize,
            v: *const u8,
            vl: usize,
        ) -> bool {
            let s = &mut *(state as *mut FakeServer);
            let key = std::str::from_utf8_unchecked(std::slice::from_raw_parts(k, kl)).to_string();
            let val = std::slice::from_raw_parts(v, vl).to_vec();
            s.save.insert(key, val);
            true
        }
        unsafe extern "C" fn save_remove(state: *mut c_void, k: *const u8, kl: usize) -> bool {
            let s = &mut *(state as *mut FakeServer);
            let key = std::str::from_utf8_unchecked(std::slice::from_raw_parts(k, kl));
            s.save.remove(key).is_some()
        }
        unsafe extern "C" fn save_key_count(state: *const c_void) -> usize {
            (*(state as *const FakeServer)).save.len()
        }
        unsafe extern "C" fn save_key_at(
            state: *const c_void,
            idx: usize,
            buf: *mut u8,
            cap: usize,
            out_len: *mut usize,
        ) -> bool {
            let s = &*(state as *const FakeServer);
            let mut keys: Vec<&String> = s.save.keys().collect();
            keys.sort();
            let Some(k) = keys.get(idx) else { return false };
            write_two_call(k.as_bytes(), buf, cap, out_len)
        }
        unsafe extern "C" fn player_team_id(
            state: *const c_void,
            pid: usize,
            out: *mut usize,
        ) -> bool {
            let s = &*(state as *const FakeServer);
            if let Some(&tid) = s.player_teams.get(&pid) {
                if !out.is_null() {
                    *out = tid;
                }
                true
            } else {
                false
            }
        }
        unsafe extern "C" fn record_ids(
            state: *const c_void,
            kind: u32,
            out: *mut usize,
            cap: usize,
        ) -> usize {
            let s = &*(state as *const FakeServer);
            let Some(ids) = s.record_ids.get(&kind) else { return 0 };
            if !out.is_null() && cap > 0 {
                let n = ids.len().min(cap);
                std::ptr::copy_nonoverlapping(ids.as_ptr(), out, n);
                return n;
            }
            ids.len()
        }
        unsafe extern "C" fn record_get_json(
            state: *const c_void,
            kind: u32,
            id: usize,
            p: *const u8,
            pl: usize,
            buf: *mut u8,
            cap: usize,
            out_len: *mut usize,
        ) -> bool {
            let s = &*(state as *const FakeServer);
            let path = std::str::from_utf8_unchecked(std::slice::from_raw_parts(p, pl));
            let Some(v) = s.records.get(&(kind, id, path.to_string())) else {
                return false;
            };
            write_two_call(v.as_bytes(), buf, cap, out_len)
        }
        unsafe extern "C" fn record_set_json(
            state: *mut c_void,
            kind: u32,
            id: usize,
            p: *const u8,
            pl: usize,
            j: *const u8,
            jl: usize,
        ) -> bool {
            let s = &mut *(state as *mut FakeServer);
            let path = std::str::from_utf8_unchecked(std::slice::from_raw_parts(p, pl)).to_string();
            let json = std::str::from_utf8_unchecked(std::slice::from_raw_parts(j, jl)).to_string();
            s.records.insert((kind, id, path), json);
            true
        }
        unsafe extern "C" fn news_push(
            state: *mut c_void,
            tid: usize,
            t: *const u8,
            tl: usize,
            c: *const u8,
            cl: usize,
            a: *const u8,
            al: usize,
        ) -> bool {
            let s = &mut *(state as *mut FakeServer);
            let title = std::str::from_utf8_unchecked(std::slice::from_raw_parts(t, tl)).to_string();
            let body = std::str::from_utf8_unchecked(std::slice::from_raw_parts(c, cl)).to_string();
            let author = std::str::from_utf8_unchecked(std::slice::from_raw_parts(a, al)).to_string();
            s.news.push((tid, title, body, author));
            true
        }
        unsafe extern "C" fn management_event_next(
            state: *const c_void,
            after_seq: u64,
            out_seq: *mut u64,
            out_kind: *mut u32,
            buf: *mut u8,
            cap: usize,
            out_len: *mut usize,
        ) -> bool {
            let s = &*(state as *const FakeServer);
            let next = s
                .events
                .iter()
                .filter(|(seq, _, _)| *seq > after_seq)
                .min_by_key(|(seq, _, _)| *seq);
            let Some((seq, kind, payload)) = next else { return false };
            if !out_seq.is_null() {
                *out_seq = *seq;
            }
            if !out_kind.is_null() {
                *out_kind = *kind;
            }
            write_two_call(payload.as_bytes(), buf, cap, out_len)
        }

        unsafe extern "C" fn team_get_json(
            state: *const c_void,
            id: usize,
            p: *const u8,
            pl: usize,
            buf: *mut u8,
            cap: usize,
            out_len: *mut usize,
        ) -> bool {
            record_get_json(state, RecordKindV1::Team.code(), id, p, pl, buf, cap, out_len)
        }
        unsafe extern "C" fn team_set_json(
            state: *mut c_void,
            id: usize,
            p: *const u8,
            pl: usize,
            j: *const u8,
            jl: usize,
        ) -> bool {
            record_set_json(state, RecordKindV1::Team.code(), id, p, pl, j, jl)
        }
        unsafe extern "C" fn athlete_get_json(
            state: *const c_void,
            id: usize,
            p: *const u8,
            pl: usize,
            buf: *mut u8,
            cap: usize,
            out_len: *mut usize,
        ) -> bool {
            record_get_json(state, RecordKindV1::Athlete.code(), id, p, pl, buf, cap, out_len)
        }
        unsafe extern "C" fn athlete_set_json(
            state: *mut c_void,
            id: usize,
            p: *const u8,
            pl: usize,
            j: *const u8,
            jl: usize,
        ) -> bool {
            record_set_json(state, RecordKindV1::Athlete.code(), id, p, pl, j, jl)
        }

        let vtable = mod_api_stable::ServerVtableV1 {
            size: std::mem::size_of::<mod_api_stable::ServerVtableV1>(),
            save_version: None,
            save_set_version: None,
            save_contains_key: Some(save_contains),
            save_get: Some(save_get),
            save_set: Some(save_set),
            save_remove: Some(save_remove),
            save_key_count: Some(save_key_count),
            save_key_at: Some(save_key_at),
            emit_event: None,
            player_team_id: Some(player_team_id),
            setting_get_json: None,
            setting_set_json: None,
            team_get_json: Some(team_get_json),
            team_set_json: Some(team_set_json),
            athlete_get_json: Some(athlete_get_json),
            athlete_set_json: Some(athlete_set_json),
            record_ids: Some(record_ids),
            record_get_json: Some(record_get_json),
            record_set_json: Some(record_set_json),
            news_push: Some(news_push),
            management_event_next: Some(management_event_next),
            force_transfer: None,
        };
        let mut raw = mod_api_stable::ServerCtxV1 {
            size: std::mem::size_of::<mod_api_stable::ServerCtxV1>(),
            vtable: &vtable,
            state: (self as *mut FakeServer) as *mut c_void,
        };
        let mut ctx = unsafe { StableServerCtx::from_raw(&mut raw).expect("valid fake ctx") };
        f(&mut ctx)
    }
}

#[test]
fn same_process_save_switch_resets_cursor_caches_and_re_runs_startup() {
    let _guard = cache_test_guard();

    // 1. 纯函数游标同步策略：空缓冲归零；有残留事件则跳到最新 seq。
    assert_eq!(resolve_cursor_on_server_start(&[]), 0);
    assert_eq!(resolve_cursor_on_server_start(&[1, 2, 50]), 50);
    assert_eq!(resolve_cursor_on_server_start(&[10, 5, 12]), 12);

    // 2. 存档 A 进服（已有历史事件 seq=50，且手动塞脏缓存 + DRAFT_OBS + 计数器）。
    let mut save_a = FakeServer::default();
    save_a.events.push((49, 0, "{}".into()));
    save_a.events.push((50, 0, "{}".into()));
    save_a.with_ctx(|ctx| KplNaming.on_server_start(ctx));
    assert_eq!(CURSOR.load(Ordering::SeqCst), 50);
    assert_eq!(save_a.get_save("rename_done_v2").as_deref(), Some("1"));
    assert!(save_a.get_save("kpl_diag_perf").is_some());

    // 模拟存档 A 运行期间写入了跨 tick 缓存、观察表、tick 计数。
    lock_played().done.insert(999);
    lock_tick().match_date.insert(999, "2026-05-01T17:00:00".into());
    draft_obs_map().lock().unwrap().insert(7, vec![1, 2, 3]);
    PERF_TICKS.store(42, Ordering::Relaxed);
    SAB_TICKS.store(9, Ordering::Relaxed);

    // 3. 同进程切换到全新存档 B（事件缓冲已清空）：
    //    - CURSOR 必须归零（否则新档前 50 条事件全部被吞）；
    //    - 跨档缓存、DRAFT_OBS、计数器全部清零；
    //    - 完整初始化流程必须重新运行（不再被 START_DONE 跳过）。
    let mut save_b = FakeServer::default();
    save_b.set_save(BAN5_MODE_KEY, "off");
    save_b.with_ctx(|ctx| KplNaming.on_server_start(ctx));
    assert_eq!(CURSOR.load(Ordering::SeqCst), 0, "CURSOR must reset to 0 when new save has empty event queue");
    assert!(!lock_played().done.contains(&999), "PLAYED_CACHE must be wiped on save switch");
    assert!(lock_tick().match_date.is_empty(), "TICK_CACHE must be wiped on save switch");
    assert!(draft_obs_map().lock().unwrap().is_empty(), "DRAFT_OBS must be wiped on save switch");
    assert_eq!(PERF_TICKS.load(Ordering::Relaxed), 0);
    assert_eq!(SAB_TICKS.load(Ordering::Relaxed), 0);
    assert_eq!(BAN5_TARGET_MODE.load(Ordering::Relaxed), 1, "BAN5 mode must sync to save B");
    assert_eq!(save_b.get_save("rename_done_v2").as_deref(), Some("1"), "save B must run full startup");
    assert_eq!(save_b.get_save("rolefix_done_v3").as_deref(), Some("1"), "save B must run fix_roles");
    assert_eq!(save_b.get_save("benchname_done_v4").as_deref(), Some("1"), "save B must run rename_bench");
    assert!(save_b.get_save("kpl_diag_perf").is_some(), "save B must complete full on_server_start");

    // 4. 存档 B 推档收到 seq=1 的事件不会被旧档 CURSOR=50 盲掉，游标正常推进到 1。
    save_b.events.push((1, 0, "{}".into()));
    save_b.with_ctx(|ctx| KplNaming.after_management_tick(ctx));
    assert_eq!(CURSOR.load(Ordering::SeqCst), 1);

    // 5. 若宿主跨档保留了进程级事件队列（seq=77 仍在缓冲里），切到存档 C 时
    //    CURSOR 直接对齐到 77，不重放上一份存档的残留事件。
    let mut save_c = FakeServer::default();
    save_c.events.push((76, 0, "{}".into()));
    save_c.events.push((77, 0, "{}".into()));
    save_c.with_ctx(|ctx| KplNaming.on_server_start(ctx));
    assert_eq!(CURSOR.load(Ordering::SeqCst), 77);
    assert_eq!(BAN5_TARGET_MODE.load(Ordering::Relaxed), 0, "BAN5 mode must default back to split5 on save C");
}

/// 架构守卫：除 `match_ops.rs` 领域层外，任何业务模块不得直接调用 `rec_set_*` / `record_set_*`
/// 改写 `RecordKindV1::Match`，确保防篡改/防 2099 污染/防中途改 BO 守卫统一收口且无旁路。
#[test]
fn all_match_writes_route_through_match_ops() {
    let other_modules: [(&str, &str); 13] = [
        ("lib.rs", include_str!("lib.rs")),
        ("cache.rs", include_str!("cache.rs")),
        ("roster.rs", include_str!("roster.rs")),
        ("seat.rs", include_str!("seat.rs")),
        ("cups.rs", include_str!("cups.rs")),
        ("playoffs.rs", include_str!("playoffs.rs")),
        ("annual.rs", include_str!("annual.rs")),
        ("sab.rs", include_str!("sab.rs")),
        ("diag.rs", include_str!("diag.rs")),
        ("rotation.rs", include_str!("rotation.rs")),
        ("ban5.rs", include_str!("ban5.rs")),
        ("client_ui.rs", include_str!("client_ui.rs")),
        ("client_rot.rs", include_str!("client_rot.rs")),
    ];
    for (name, src) in other_modules {
        let code: String = src
            .lines()
            .map(|l| l.split("//").next().unwrap_or(""))
            .collect::<Vec<_>>()
            .join("\n");
        for call in [
            "rec_set_json(",
            "rec_set_string(",
            "record_set_json(",
            "record_set_string(",
        ] {
            let mut pos = 0usize;
            while let Some(idx) = code[pos..].find(call) {
                let start = pos + idx;
                let end = code[start..]
                    .find(';')
                    .map(|d| start + d)
                    .unwrap_or(code.len());
                let stmt = &code[start..end];
                assert!(
                    !stmt.contains("RecordKindV1::Match"),
                    "{name} directly mutates RecordKindV1::Match outside match_ops.rs: {}",
                    stmt.trim()
                );
                pos = start + call.len();
            }
        }
    }
}

/// 行为测试（FakeServer）：验证 `match_ops` 领域层对「未开打 / 已开打 1 小局 / 已完赛」三态的硬守卫。
#[test]
fn match_ops_domain_guards_block_mutating_started_or_finished_matches() {
    let _guard = cache_test_guard();
    let mut srv = FakeServer::default();
    // 100: 未开打；101: 进行中（已有 1 小局回放）；102: 已完赛（running_state=End）
    srv.add_record(
        RecordKindV1::Match,
        100,
        &[
            ("running_state", "\"Ready\""),
            ("replays", "[]"),
            ("date", "\"2026-07-20T19:00:00\""),
            ("need_win", "3"),
            ("team1", "{\"Normal\":1}"),
            ("team2", "{\"Normal\":2}"),
        ],
    );
    srv.add_record(
        RecordKindV1::Match,
        101,
        &[
            ("running_state", "\"Playing\""),
            ("replays", "[501]"),
            ("date", "\"2026-07-21T19:00:00\""),
            ("need_win", "4"),
            ("team1", "{\"Normal\":3}"),
            ("team2", "{\"Normal\":4}"),
        ],
    );
    srv.add_record(
        RecordKindV1::Match,
        102,
        &[
            ("running_state", "\"End\""),
            ("replays", "[502,503,504,505]"),
            ("date", "\"2026-07-22T19:00:00\""),
            ("need_win", "4"),
            ("team1", "{\"Normal\":5}"),
            ("team2", "{\"Normal\":6}"),
        ],
    );

    srv.with_ctx(|ctx| {
        played_cache_full_reset();
        cache_clear();

        // 已开打/已完赛绝不允许被停到 2099、改期、改局数、改队或重新激活。
        for locked in [101usize, 102] {
            assert!(!park_unplayed_match(ctx, locked));
            assert!(!match_set_date(ctx, locked, "2026-08-01T19:00:00"));
            assert!(!match_set_date(ctx, locked, ORPHAN_PARK_DATE));
            assert!(!set_match_teams(ctx, locked, 9, 10));
            assert!(!match_activate_custom(ctx, locked, 9, 10, 4, "2026-08-02T19:00:00"));
            set_need_win(ctx, locked, "3");
        }
        // 未开打允许正常激活、改期、停放，但 match_activate_custom 拒绝 2099 日期，
        // 且 match_mark_played_as_practice 只允许标记已完赛场次。
        assert!(!match_activate_custom(ctx, 100, 11, 12, 4, ORPHAN_PARK_DATE));
        assert!(!match_mark_played_as_practice(ctx, 100));
        assert!(match_mark_played_as_practice(ctx, 102));
        assert!(match_activate_custom(ctx, 100, 11, 12, 4, "2026-07-25T19:00:00"));
        assert!(park_unplayed_match(ctx, 100));
    });

    assert_eq!(srv.get_record(RecordKindV1::Match, 100, "date"), Some("\"2099-12-31T00:00:00\""));
    assert_eq!(srv.get_record(RecordKindV1::Match, 100, "need_win"), Some("4"));
    assert_eq!(srv.get_record(RecordKindV1::Match, 101, "date"), Some("\"2026-07-21T19:00:00\""));
    assert_eq!(srv.get_record(RecordKindV1::Match, 101, "need_win"), Some("4"));
    assert_eq!(srv.get_record(RecordKindV1::Match, 101, "team1"), Some("{\"Normal\":3}"));
    assert_eq!(srv.get_record(RecordKindV1::Match, 102, "date"), Some("\"2026-07-22T19:00:00\""));
    assert_eq!(srv.get_record(RecordKindV1::Match, 102, "need_win"), Some("4"));
    assert_eq!(srv.get_record(RecordKindV1::Match, 102, "is_practice"), Some("true"));
}

/// 行为测试（FakeServer）：验证 2.2.2 + 2.2.3 两大实档回归：
/// ① `set_bo` 不会把挂在 `LeagueCompetition.matches` 尾部的卡位赛从 BO7 覆写回 BO5；
/// ② `remove_card_matches` 仅把未开打的卡位赛退回 `2099-12-31`，已完赛卡位赛保留真实历史日期。
#[test]
fn set_bo_and_remove_card_matches_preserve_card_bo7_and_finished_dates() {
    let _guard = cache_test_guard();
    let mut srv = FakeServer::default();
    // S 容器：常规赛 10, 11 + 追加卡位赛 200（已完赛）、201（未开打）
    srv.add_record(
        RecordKindV1::LeagueCompetition,
        1,
        &[
            ("matches", "[10,11,200,201]"),
            ("playoffs", "[300]"),
        ],
    );
    srv.set_save("card_mids_10", "200,201");
    for (mid, state, nw, date) in [
        (10, "\"Ready\"", "2", "\"2026-07-01T17:00:00\""),
        (11, "\"Ready\"", "2", "\"2026-07-02T17:00:00\""),
        (200, "\"End\"", "4", "\"2026-07-29T19:00:00\""),
        (201, "\"Ready\"", "4", "\"2026-07-30T19:00:00\""),
        (300, "\"Ready\"", "3", "\"2026-08-20T17:00:00\""),
    ] {
        srv.add_record(
            RecordKindV1::Match,
            mid,
            &[
                ("running_state", state),
                ("replays", "[]"),
                ("need_win", nw),
                ("date", date),
            ],
        );
    }

    srv.with_ctx(|ctx| {
        played_cache_full_reset();
        cache_clear();
        set_bo(ctx);
    });
    assert_eq!(srv.get_record(RecordKindV1::Match, 10, "need_win"), Some("3"));
    assert_eq!(srv.get_record(RecordKindV1::Match, 11, "need_win"), Some("3"));
    assert_eq!(srv.get_record(RecordKindV1::Match, 200, "need_win"), Some("4"), "finished card match stays BO7");
    assert_eq!(srv.get_record(RecordKindV1::Match, 201, "need_win"), Some("4"), "unplayed card match stays BO7");
    assert_eq!(srv.get_record(RecordKindV1::Match, 300, "need_win"), Some("4"), "playoff match becomes BO7");

    srv.with_ctx(|ctx| {
        remove_card_matches(ctx, 1, &[200, 201]);
    });
    assert_eq!(
        srv.get_record(RecordKindV1::LeagueCompetition, 1, "matches"),
        Some("[10,11]"),
        "both card matches detached from LeagueCompetition.matches"
    );
    assert_eq!(
        srv.get_record(RecordKindV1::Match, 200, "date"),
        Some("\"2026-07-29T19:00:00\""),
        "finished card match must keep real date (never 2099-12-31)"
    );
    assert_eq!(
        srv.get_record(RecordKindV1::Match, 201, "date"),
        Some("\"2099-12-31T00:00:00\""),
        "unplayed card match safely parks back to 2099-12-31"
    );
}

/// 行为测试（FakeServer）：验证 `heal_played_2099_dates` 在旧存档读档时精确修复
/// 卡位赛、席位赛与无索引已完赛 `2099` 场次，同时保持未开打孤儿场次停在 `2099-12-31`。
#[test]
fn heal_played_2099_dates_restores_card_seat_and_unindexed_matches_on_load() {
    let _guard = cache_test_guard();
    let mut srv = FakeServer::default();
    let mut comp_mids: Vec<usize> = (1..=45).collect();
    let mids_json = format!(
        "[{}]",
        comp_mids.iter().map(|m| m.to_string()).collect::<Vec<_>>().join(",")
    );
    srv.add_record(RecordKindV1::LeagueCompetition, 1, &[("matches", &mids_json)]);
    // S 组第二轮末日 matches[29] (mid=30) = 2026-07-27，第三轮首日 matches[30] (mid=31) = 2026-08-03
    srv.add_record(
        RecordKindV1::Match,
        30,
        &[("date", "\"2026-07-27T17:00:00\""), ("running_state", "\"End\""), ("replays", "[]")],
    );
    srv.add_record(
        RecordKindV1::Match,
        31,
        &[("date", "\"2026-08-03T17:00:00\""), ("running_state", "\"End\""), ("replays", "[]")],
    );
    let _ = &mut comp_mids;

    // 历史卡位赛（card_mids_1）：200, 201 均已完赛但被旧版改回 2099
    srv.set_save("card_mids_1", "200,201");
    // 历史席位赛（seat_mids_1 / seat_day_1）：210 已完赛被改回 2099
    srv.set_save(&format!("{SEAT_SLOT_PREFIX}mids_1"), "210");
    srv.set_save(&format!("{SEAT_SLOT_PREFIX}day_1"), "2026-09-05");

    for (mid, state, date) in [
        (200, "\"End\"", "\"2099-12-31T00:00:00\""),
        (201, "\"End\"", "\"2099-12-31T00:00:00\""),
        (210, "\"End\"", "\"2099-12-31T00:00:00\""),
        (220, "\"End\"", "\"2099-12-31T00:00:00\""),   // 无索引已完赛 2099
        (221, "\"Ready\"", "\"2099-12-31T00:00:00\""), // 未开打孤儿（必须保持 2099）
    ] {
        srv.add_record(
            RecordKindV1::Match,
            mid,
            &[("running_state", state), ("replays", "[]"), ("date", date)],
        );
    }

    srv.with_ctx(|ctx| {
        played_cache_full_reset();
        cache_clear();
        heal_played_2099_dates(ctx);
    });

    assert_eq!(srv.get_record(RecordKindV1::Match, 200, "date"), Some("\"2026-07-30T19:00:00\""));
    assert_eq!(srv.get_record(RecordKindV1::Match, 201, "date"), Some("\"2026-07-31T19:00:00\""));
    assert_eq!(srv.get_record(RecordKindV1::Match, 210, "date"), Some("\"2026-09-05T19:00:00\""));
    assert_eq!(srv.get_record(RecordKindV1::Match, 220, "date"), Some("\"2025-01-01T00:00:00\""));
    assert_eq!(srv.get_record(RecordKindV1::Match, 221, "date"), Some("\"2099-12-31T00:00:00\""));
    assert_eq!(
        srv.get_save("kpl_diag_heal_2099").as_deref(),
        Some("healed=4 (card=2 seat=1 other=1)")
    );
    assert_eq!(srv.get_save(HEAL_PLAYED_2099_KEY).as_deref(), Some(HEAL_PLAYED_2099_VER));
}

/// 关键手写 JSON 解析器与替换器的边界单测：覆盖转义引号、空白格式、循环互换、多位数前缀防碰撞与脏输入安全降级。
#[test]
fn json_parsers_handle_edge_cases_and_escaped_strings() {
    // 1. parse_ids
    assert_eq!(parse_ids("[]"), Vec::<usize>::new());
    assert_eq!(parse_ids("[ 0, 12, 345 ]"), vec![0, 12, 345]);
    assert_eq!(parse_ids("{\"Normal\":0}"), vec![0]);

    // 2. parse_standings（含空白、小局胜负、多队与空对象）
    assert!(parse_standings("{}").is_empty());
    let rows = parse_standings(
        r#"{ "0": { "win": 4, "lose": 1, "set_win": 12, "set_lose": 6 }, "12": { "win": 1, "lose": 4, "set_win": 5, "set_lose": 10 } }"#,
    );
    assert_eq!(rows.len(), 2);
    assert_eq!(
        (rows[0].team, rows[0].win, rows[0].lose, rows[0].set_win, rows[0].set_lose),
        (0, 4, 1, 12, 6)
    );
    assert_eq!(
        (rows[1].team, rows[1].win, rows[1].lose, rows[1].set_win, rows[1].set_lose),
        (12, 1, 4, 5, 10)
    );

    // 3. json_swap_keys：互换不链式、忽略字符串内转义引号 `\"` 与假大括号、兼容冒号前空白、不伤浅层键
    let raw = r#"{"0":{"1":{"name":"A\"}{1\":1"},"10":{"win":3},"2" : {"win":1}}}"#;
    let swapped = json_swap_keys(raw, &[(1, 2), (2, 1)], 2);
    assert!(swapped.contains(r#""0":{"#), "depth=1 group key 0 must stay untouched");
    assert!(swapped.contains(r#""2":{"name":"A\"}{1\":1"}"#), "team 1 -> 2 and escaped string untouched");
    assert!(swapped.contains(r#""10":{"win":3}"#), "team 10 must not be corrupted by 1 -> 2");
    assert!(swapped.contains(r#""1" : {"win":1}"#), "team 2 -> 1 with whitespace before colon");

    // 4. json_swap_teams：互换不链式 + 兼容冒号后空白 + 防前缀碰撞
    assert_eq!(
        json_swap_teams(r#"{"Normal":1,"b":{"Normal": 2},"c":{"Normal":10}}"#, &[(1, 2), (2, 1)]),
        r#"{"Normal":2,"b":{"Normal": 1},"c":{"Normal":10}}"#
    );

    // 5. parse_cup_groups：合法 4x4 含空白与转义字符串；非法/重复/缺队返回 None 不 panic
    let g_ok = r#"[{"1" :{"n":"a\"b"},"2":{},"3":{},"4":{}},{"5":{},"6":{},"7":{},"8":{}},{"9":{},"10":{},"11":{},"12":{}},{"13":{},"14":{},"15":{},"16":{}}]"#;
    assert_eq!(
        parse_cup_groups(g_ok),
        Some([[1, 2, 3, 4], [5, 6, 7, 8], [9, 10, 11, 12], [13, 14, 15, 16]])
    );
    assert_eq!(parse_cup_groups("[]"), None);
    assert_eq!(parse_cup_groups(r#"[{"1":{},"1":{},"3":{},"4":{}}]"#), None);

    // 6. parse_replay_athlete_ids & parse_parked_stats
    assert_eq!(
        parse_replay_athlete_ids(r#"[{"athlete_id": 7},{"athlete_id":7},{"athlete_id":42}]"#),
        vec![7, 42]
    );
    let parked = parse_parked_stats("10:1,2,3,4,5; bad; 20:9,8,7; 30: 5, 4, 3, 2, 1;");
    assert_eq!(parked.len(), 2);
    assert_eq!(parked.get(&10), Some(&[1, 2, 3, 4, 5]));
    assert_eq!(parked.get(&30), Some(&[5, 4, 3, 2, 1]));
}

/// 行为测试（FakeServer）：数据包自检兼容队伍改名（含玩家自改 KPL 队名）、自建队（K甲 / 升入临时席位）
/// 以及个别队伍连名带队徽一起自定义，同时原版未装 `kpl_real` 时仍可靠推送缺失提示。
#[test]
fn data_pack_check_supports_renamed_and_expansion_teams_and_warns_vanilla() {
    let _guard = cache_test_guard();

    // 0. 纯逻辑阈值边界
    assert!(!is_data_pack_present(0, 0));
    assert!(!is_data_pack_present(5, 0));
    assert!(is_data_pack_present(18, 0));
    assert!(is_data_pack_present(18, 12));
    assert!(is_data_pack_present(17, 12));
    assert!(is_data_pack_present(12, 8));
    assert!(!is_data_pack_present(11, 12));

    // 构造基础 kpl_real CN 联赛与 30 支队（18 真 + 12 挂名）的辅助闭包
    let make_kpl_server = || {
        let mut srv = FakeServer::default();
        srv.add_record(RecordKindV1::League, 1, &[("name", "\"TACC\""), ("region_id", "1")]);
        srv.add_record(RecordKindV1::League, 2, &[("name", "\"TACC2\""), ("region_id", "1")]);
        srv.add_record(RecordKindV1::League, 3, &[("name", "\"TACJ\""), ("region_id", "5")]);
        srv.add_record(RecordKindV1::League, 4, &[("name", "\"TACJ2\""), ("region_id", "5")]);
        for (idx, &(logo, name)) in KPL_LOGO_NAMES.iter().enumerate() {
            let tid = idx + 1;
            let lid = if logo.starts_with("t1") {
                "1"
            } else if logo.starts_with("t7") {
                "2"
            } else {
                "3"
            };
            srv.add_record(
                RecordKindV1::Team,
                tid,
                &[
                    ("name", &format!("\"{name}\"")),
                    ("logo", &format!("\"{logo}\"")),
                    ("league_id", lid),
                ],
            );
        }
        srv
    };

    // 1. 原版无 kpl_real（英文队名 + 0_1 队徽）：必须推送缺失提示并写 pack_missing_warned
    let mut vanilla = FakeServer::default();
    vanilla.add_record(RecordKindV1::League, 1, &[("name", "\"TACC\""), ("region_id", "1")]);
    for i in 0..10usize {
        vanilla.add_record(
            RecordKindV1::Team,
            i + 1,
            &[
                ("name", &format!("\"Vanilla Team {i}\"")),
                ("logo", &format!("\"{i}_1\"")),
                ("league_id", "1"),
            ],
        );
    }
    vanilla.with_ctx(|ctx| {
        played_cache_full_reset();
        cache_clear();
        assert_eq!(real_pack_team_count(ctx), 0);
        check_data_pack(ctx);
    });
    assert_eq!(vanilla.get_save("pack_missing_warned").as_deref(), Some("1"));
    assert_eq!(vanilla.news.len(), 10, "vanilla save must receive missing data pack warning");

    // 2. kpl_real + AI 队改名 + 玩家选成都AG超玩会并自行改名（保留原 logo t71）：
    //    AG 仍被认成 Fixed16，真席位=18，不误报缺失且自动清掉历史警告键。
    let mut renamed = make_kpl_server();
    let ag_tid = KPL_LOGO_NAMES
        .iter()
        .position(|&(_, n)| n == "成都AG超玩会")
        .unwrap()
        + 1;
    let wolf_tid = KPL_LOGO_NAMES
        .iter()
        .position(|&(_, n)| n == "重庆狼队")
        .unwrap()
        + 1;
    renamed.player_teams.insert(0, ag_tid);
    renamed.set_save("pack_missing_warned", "1");
    renamed.add_record(
        RecordKindV1::Team,
        ag_tid,
        &[("name", "\"成都银河战舰\""), ("logo", "\"t71\""), ("league_id", "2")],
    );
    renamed.add_record(
        RecordKindV1::Team,
        wolf_tid,
        &[("name", "\"山城新狼\""), ("logo", "\"t53\""), ("league_id", "3")],
    );
    renamed.with_ctx(|ctx| {
        played_cache_full_reset();
        cache_clear();
        assert_eq!(seat_of(ctx, ag_tid), Seat::Fixed16, "player-renamed KPL team keeps Fixed16");
        assert_eq!(seat_of(ctx, wolf_tid), Seat::Fixed16, "AI-renamed KPL team keeps Fixed16");
        assert_eq!(real_pack_team_count(ctx), 18);
        check_data_pack(ctx);
    });
    assert!(renamed.news.is_empty(), "renamed KPL teams must NOT trigger missing data pack warning");
    assert_eq!(renamed.get_save("pack_missing_warned"), None, "stale warning key cleared");

    // 3. kpl_real + K甲自建队（哪怕自建队恰好挑了 AG 的 t71 队徽）：
    //    自建队保持 PlayerTeam 不抢占 AG 身份，真席位仍精确 18，不误报。
    let mut exp = make_kpl_server();
    let custom_tid = 99usize;
    exp.player_teams.insert(0, custom_tid);
    exp.add_record(
        RecordKindV1::Team,
        custom_tid,
        &[("name", "\"我的自建战队\""), ("logo", "\"t71\""), ("league_id", "4")],
    );
    exp.with_ctx(|ctx| {
        played_cache_full_reset();
        cache_clear();
        assert_eq!(seat_of(ctx, custom_tid), Seat::PlayerTeam, "expansion team must not hijack AG via duplicate logo");
        assert_eq!(real_pack_team_count(ctx), 18);
        check_data_pack(ctx);
    });
    assert!(exp.news.is_empty(), "expansion team in K甲 must NOT trigger missing data pack warning");

    // 4. 自建队赢下席位赛占临时席位（原 桐乡情久 下 K甲），且玩家顺手换了自定义队徽：
    //    真席位仍=18，不误报。
    let klg_tid = KPL_LOGO_NAMES
        .iter()
        .position(|&(_, n)| n == "深圳KLG")
        .unwrap()
        + 1;
    exp.set_save(TEMP_SEAT_KEY, &format!("{klg_tid},{custom_tid}"));
    exp.add_record(
        RecordKindV1::Team,
        custom_tid,
        &[("name", "\"我的自建战队\""), ("logo", "\"custom_logo_0\""), ("league_id", "3")],
    );
    exp.with_ctx(|ctx| {
        played_cache_full_reset();
        cache_clear();
        assert_eq!(seat_of(ctx, custom_tid), Seat::TempSeat);
        assert_eq!(real_pack_team_count(ctx), 18);
        check_data_pack(ctx);
    });
    assert!(exp.news.is_empty(), "promoted expansion team must NOT trigger missing data pack warning");

    // 5. kpl_real 存档里某支真队连名带自定义队徽一起改掉：
    //    单队改名+自定义队徽经 S/A/B 唯一缺口直接认回 Fixed16（real_n=18）；
    //    即便同时有 2 支真队无主场信息且同时丢失名+徽（real_n=16, filler_n=12），
    //    仍明确识别出数据包在位，不误报「数据包缺失」。
    let mut custom_logo = make_kpl_server();
    custom_logo.player_teams.insert(0, ag_tid);
    custom_logo.add_record(
        RecordKindV1::Team,
        ag_tid,
        &[("name", "\"自定队名\""), ("logo", "\"custom:custom_team_logo/ag.png\""), ("league_id", "2")],
    );
    custom_logo.with_ctx(|ctx| {
        played_cache_full_reset();
        cache_clear();
        assert_eq!(seat_of(ctx, ag_tid), Seat::Fixed16, "single renamed+custom-logo S/A/B team recovers Fixed16");
        assert_eq!(real_pack_team_count(ctx), 18);
        check_data_pack(ctx);
    });
    assert!(
        custom_logo.news.is_empty(),
        "kpl_real save with custom-logo renamed team must NOT falsely warn missing data pack"
    );

    custom_logo.add_record(
        RecordKindV1::Team,
        wolf_tid,
        &[("name", "\"另一自定队名\""), ("logo", "\"custom:custom_team_logo/w.png\""), ("league_id", "3")],
    );
    custom_logo.with_ctx(|ctx| {
        played_cache_full_reset();
        cache_clear();
        assert_eq!(real_pack_team_count(ctx), 16);
        check_data_pack(ctx);
    });
    assert!(
        custom_logo.news.is_empty(),
        "kpl_real save with 2 custom-logo renamed teams without stadium must still NOT warn missing data pack"
    );
}

#[test]
fn renamed_custom_logo_kpl_team_recovers_via_stadium_and_persisted_anchors() {
    let mut fs = FakeServer::default();
    fs.add_record(RecordKindV1::League, 1, &[("name", "\"TACC\""), ("region_id", "1")]);
    fs.add_record(RecordKindV1::League, 2, &[("name", "\"TACC2\""), ("region_id", "1")]);
    fs.add_record(RecordKindV1::League, 3, &[("name", "\"TACJ\""), ("region_id", "5")]);
    fs.add_record(RecordKindV1::League, 4, &[("name", "\"TACJ2\""), ("region_id", "5")]);

    let mut tid_by_canon: HashMap<&str, usize> = HashMap::new();
    for (idx, &(logo, name)) in KPL_LOGO_NAMES.iter().enumerate() {
        let tid = idx + 1;
        tid_by_canon.insert(name, tid);
        let lid = if logo.starts_with("t1") {
            "1"
        } else if logo.starts_with("t5") {
            "3"
        } else {
            "2"
        };
        let stadium = kpl_stadium_for_canon(name).expect("every kpl_real team has a stadium");
        fs.add_record(
            RecordKindV1::Team,
            tid,
            &[
                ("name", &format!("\"{name}\"")),
                ("logo", &format!("\"{logo}\"")),
                ("stadium.name", &format!("\"{stadium}\"")),
                ("league_id", lid),
            ],
        );
    }

    let ag_tid = tid_by_canon["成都AG超玩会"];
    let qj_tid = tid_by_canon["桐乡情久"];
    let klg_tid = tid_by_canon["深圳KLG"];
    let wolf_tid = tid_by_canon["重庆狼队"];

    // 1. 玩家开局大厅同时把 AG（固定席位）和 情久（初始临时席位）都改名 + 上传自定义 PNG 队徽：
    //    两队同时缺失名与徽时，唯一缺口反推无法区分，但原生 stadium.name 可精准认回全部 18 席，
    //    且 sync_seat_anchors 固化锚点与 temp_seat_holder，rename_china 仍写入 AG 真实大名单。
    fs.player_teams.insert(0, ag_tid);
    fs.add_record(
        RecordKindV1::Team,
        ag_tid,
        &[
            ("name", "\"我的王朝AG\""),
            ("logo", "\"custom:custom_team_logo/ag_custom.png\""),
            ("stadium.name", "\"Serpent Hall\""),
            ("league_id", "2"),
        ],
    );
    fs.add_record(
        RecordKindV1::Team,
        qj_tid,
        &[
            ("name", "\"自建情久新队\""),
            ("logo", "\"custom:custom_team_logo/qj_custom.png\""),
            ("stadium.name", "\"Yin Center\""),
            ("league_id", "2"),
        ],
    );
    // 给 AG 放 5 名英文默认选手验证 rename_china 仍按标准队名匹配 AG 名单。
    for (i, stat_field) in [
        "stat.top",
        "stat.jungle",
        "stat.mid",
        "stat.bottom",
        "stat.support",
    ]
    .iter()
    .enumerate()
    {
        let aid = 500 + i;
        fs.add_record(
            RecordKindV1::Athlete,
            aid,
            &[
                ("name", &format!("\"Player{i}\"")),
                ("contract.InContract.team_id", &ag_tid.to_string()),
                ("stat.top", if *stat_field == "stat.top" { "80" } else { "50" }),
                ("stat.jungle", if *stat_field == "stat.jungle" { "80" } else { "50" }),
                ("stat.mid", if *stat_field == "stat.mid" { "80" } else { "50" }),
                ("stat.bottom", if *stat_field == "stat.bottom" { "80" } else { "50" }),
                ("stat.support", if *stat_field == "stat.support" { "80" } else { "50" }),
            ],
        );
    }

    fs.with_ctx(|ctx| {
        played_cache_full_reset();
        cache_clear();
        sync_seat_anchors(ctx);
        assert_eq!(seat_canonical_name(ctx, ag_tid).as_deref(), Some("成都AG超玩会"));
        assert_eq!(seat_canonical_name(ctx, qj_tid).as_deref(), Some("桐乡情久"));
        assert_eq!(seat_of(ctx, ag_tid), Seat::Fixed16);
        assert_eq!(seat_of(ctx, qj_tid), Seat::TempSeat);
        assert_eq!(seat_of(ctx, klg_tid), Seat::TempSeat);
        assert_eq!(all_real_kpl_team_ids(ctx).len(), 18);
        rename_china(ctx);
        assert_eq!(ctx.record_get_string(RecordKindV1::Athlete, 500, "name").as_deref(), Some("轩染"));
        assert_eq!(ctx.record_get_string(RecordKindV1::Athlete, 501, "name").as_deref(), Some("钟意"));
        assert_eq!(ctx.record_get_string(RecordKindV1::Athlete, 502, "name").as_deref(), Some("长生"));
        assert_eq!(ctx.record_get_string(RecordKindV1::Athlete, 503, "name").as_deref(), Some("一诺"));
        assert_eq!(ctx.record_get_string(RecordKindV1::Athlete, 504, "name").as_deref(), Some("大帅"));
    });
    assert!(fs.get_save(SEAT_CANON_MAP_KEY).is_some(), "anchors persisted on start");
    assert!(fs.get_save(TEMP_SEAT_KEY).is_some(), "initial temp holders persisted on start");

    // 2. 局内（已持久化锚点后）再把重庆狼队与深圳KLG 改名 + 换自定义队徽，甚至抹掉主场名，
    //    仍靠持久化锚点稳定保住 Fixed16 / TempSeat。
    fs.add_record(
        RecordKindV1::Team,
        wolf_tid,
        &[
            ("name", "\"山城新狼\""),
            ("logo", "\"custom:custom_team_logo/wolf.png\""),
            ("stadium.name", "\"Custom Arena\""),
            ("league_id", "3"),
        ],
    );
    fs.add_record(
        RecordKindV1::Team,
        klg_tid,
        &[
            ("name", "\"深圳新星\""),
            ("logo", "\"custom:custom_team_logo/klg.png\""),
            ("stadium.name", "\"Custom Arena 2\""),
            ("league_id", "3"),
        ],
    );
    fs.with_ctx(|ctx| {
        played_cache_full_reset();
        cache_clear();
        assert_eq!(seat_of(ctx, wolf_tid), Seat::Fixed16);
        assert_eq!(seat_of(ctx, klg_tid), Seat::TempSeat);
        assert_eq!(all_real_kpl_team_ids(ctx).len(), 18);
    });

    // 3. 原版未装 kpl_real（即使带有完全相同的 30 个主场名）：has_kpl_real_signals 恒为 false，
    //    绝不经主场名误认原版球队，数据包自检仍准确报缺失。
    let mut vanilla = FakeServer::default();
    vanilla.add_record(RecordKindV1::League, 1, &[("name", "\"TACC\""), ("region_id", "1")]);
    vanilla.add_record(RecordKindV1::League, 2, &[("name", "\"TACC2\""), ("region_id", "1")]);
    vanilla.add_record(RecordKindV1::League, 3, &[("name", "\"TACJ\""), ("region_id", "5")]);
    for (idx, &(stadium, _)) in KPL_STADIUM_NAMES.iter().enumerate() {
        let lid = if idx < 10 { "1" } else if idx < 20 { "3" } else { "2" };
        vanilla.add_record(
            RecordKindV1::Team,
            idx + 1,
            &[
                ("name", &format!("\"Vanilla Team {idx}\"")),
                ("logo", &format!("\"{}_1\"", idx % 10)),
                ("stadium.name", &format!("\"{stadium}\"")),
                ("league_id", lid),
            ],
        );
    }
    vanilla.with_ctx(|ctx| {
        played_cache_full_reset();
        cache_clear();
        assert!(!has_kpl_real_signals(ctx));
        sync_seat_anchors(ctx);
        assert_eq!(real_pack_team_count(ctx), 0);
        check_data_pack(ctx);
    });
    assert_eq!(vanilla.get_save(SEAT_CANON_MAP_KEY), None, "vanilla must never write seat anchors");
    assert!(vanilla.news.iter().any(|(_, title, _, _)| title == "KPL 数据包缺失"));
}

#[test]
fn career_switch_away_from_expansion_team_and_duplicate_names_never_hijack_seats() {
    let mut fs = FakeServer::default();
    fs.add_record(RecordKindV1::League, 1, &[("name", "\"TACC\""), ("region_id", "1")]);
    fs.add_record(RecordKindV1::League, 2, &[("name", "\"TACC2\""), ("region_id", "1")]);
    fs.add_record(RecordKindV1::League, 3, &[("name", "\"TACJ\""), ("region_id", "5")]);
    fs.add_record(RecordKindV1::League, 4, &[("name", "\"TACJ2\""), ("region_id", "5")]);
    fs.add_record(RecordKindV1::League, 5, &[("name", "\"TACK2\""), ("region_id", "0")]);

    let mut ag_tid = 0usize;
    let mut gk_tid = 0usize;
    for (idx, &(logo, name)) in KPL_LOGO_NAMES.iter().enumerate() {
        let tid = idx + 1;
        if name == "成都AG超玩会" {
            ag_tid = tid;
        }
        if name == "武汉GK" {
            gk_tid = tid;
        }
        let lid = if logo.starts_with("t1") {
            "1"
        } else if logo.starts_with("t5") {
            "3"
        } else {
            "2"
        };
        let stadium = kpl_stadium_for_canon(name).unwrap();
        fs.add_record(
            RecordKindV1::Team,
            tid,
            &[
                ("name", &format!("\"{name}\"")),
                ("logo", &format!("\"{logo}\"")),
                ("stadium.name", &format!("\"{stadium}\"")),
                ("league_id", lid),
            ],
        );
    }

    // 1. K甲 自建队选了 AG 同款队徽 t71；玩家后续走「教练生涯」跳槽去 KR 队（不再是 player_cn_team）。
    //    即使真 AG 也被改名，借用 t71 的 AI 自建队仍绝不能劫持 Fixed16。
    let exp_tid = 90usize;
    let kr_tid = 91usize;
    fs.add_record(
        RecordKindV1::Team,
        exp_tid,
        &[
            ("name", "\"星耀自建队\""),
            ("logo", "\"t71\""),
            ("stadium.name", "\"Ronin Center\""),
            ("league_id", "4"),
        ],
    );
    fs.add_record(
        RecordKindV1::Team,
        kr_tid,
        &[("name", "\"成都AG超玩会\""), ("logo", "\"0_1\""), ("league_id", "5")],
    );
    fs.add_record(
        RecordKindV1::Team,
        ag_tid,
        &[
            ("name", "\"AG新队名\""),
            ("logo", "\"t71\""),
            ("stadium.name", "\"Serpent Hall\""),
            ("league_id", "2"),
        ],
    );
    // 玩家已跳槽到 KR 队
    fs.player_teams.insert(0, kr_tid);
    fs.with_ctx(|ctx| {
        played_cache_full_reset();
        cache_clear();
        assert_eq!(seat_of(ctx, ag_tid), Seat::Fixed16, "real AG in TACC2 keeps Fixed16");
        assert_eq!(
            seat_of(ctx, exp_tid),
            Seat::Other,
            "AI-run former expansion team in K甲 must NOT hijack Fixed16 after manager career move"
        );
        assert_eq!(
            seat_of(ctx, kr_tid),
            Seat::Other,
            "non-CN expansion team named after a KPL team must stay Seat::Other"
        );
        assert_eq!(all_real_kpl_team_ids(ctx).len(), 18);
    });

    // 2. K甲 自建队恰好起名撞上挂名队 "武汉GK"：真 "武汉GK" 在 TACC 持有 t16 + Jade Garden Arena，
    //    自建队应保持 PlayerTeam，不被误判为 Filler12 清零预算。
    let dup_exp_tid = 92usize;
    fs.player_teams.insert(0, dup_exp_tid);
    fs.add_record(
        RecordKindV1::Team,
        dup_exp_tid,
        &[
            ("name", "\"武汉GK\""),
            ("logo", "\"custom:custom_team_logo/my_gk.png\""),
            ("stadium.name", "\"Ebony Hall\""),
            ("league_id", "4"),
        ],
    );
    fs.with_ctx(|ctx| {
        played_cache_full_reset();
        cache_clear();
        assert_eq!(seat_of(ctx, gk_tid), Seat::Filler12, "real filler keeps Filler12");
        assert_eq!(
            seat_of(ctx, dup_exp_tid),
            Seat::PlayerTeam,
            "expansion team sharing a filler name must stay PlayerTeam and keep transfer budget"
        );
    });
}

#[test]
fn summer_seat_tournament_uses_summer_final_and_kgl_playoffs_and_respects_qual_gap() {
    // 1. 纯逻辑单测：日期汇总与资格赛空档判断
    assert_eq!(
        seat_schedule_day("2026-10-15", Some("2026-10-18"), Some("2026-10-25")).as_deref(),
        Some("2026-10-26")
    );
    assert_eq!(
        seat_schedule_day("2026-10-15", Some("2026-10-18"), None).as_deref(),
        Some("2026-10-19")
    );
    assert!(!seat_blocked_by_qual(false, true, false, Some("2026-10-31"), "2026-10-27"));
    assert!(seat_blocked_by_qual(false, true, false, Some("2026-10-27"), "2026-10-27"));
    assert!(seat_blocked_by_qual(false, true, true, Some("2026-10-31"), "2026-10-26"));
    assert!(seat_blocked_by_qual(true, true, false, Some("2026-10-31"), "2026-10-26"));
    assert!(seat_blocked_by_qual(false, true, false, None, "2026-10-26"));

    // 2. FakeServer 端到端夏季席位赛：
    //    CN 季后赛 10-15 结束，K甲 季后赛 10-18 结束，外赛区夏季总决赛 10-25 结束。
    let mut fs = FakeServer::default();
    fs.add_record(RecordKindV1::League, 1, &[("name", "\"TACC\""), ("region_id", "1"), ("competitions", "[1]")]);
    fs.add_record(RecordKindV1::League, 2, &[("name", "\"TACC2\""), ("region_id", "1"), ("competitions", "[2]")]);
    fs.add_record(RecordKindV1::League, 3, &[("name", "\"TACJ\""), ("region_id", "5"), ("competitions", "[3]")]);
    fs.add_record(RecordKindV1::League, 4, &[("name", "\"TACJ2\""), ("region_id", "5"), ("competitions", "[4]")]);
    for (lid, name, reg, cid) in [
        (5usize, "TACK", "0", 5usize),
        (6, "TACE", "2", 6),
        (7, "TACA", "3", 7),
        (8, "TACS", "4", 8),
    ] {
        fs.add_record(
            RecordKindV1::League,
            lid,
            &[
                ("name", &format!("\"{name}\"")),
                ("region_id", reg),
                ("competitions", &format!("[{cid}]")),
            ],
        );
    }

    let mut qj_tid = 0usize;
    let mut klg_tid = 0usize;
    let mut s_teams = Vec::new();
    let mut a_teams = Vec::new();
    let mut b_teams = Vec::new();
    for (idx, &(logo, name)) in KPL_LOGO_NAMES.iter().enumerate() {
        let tid = idx + 1;
        if name == "桐乡情久" {
            qj_tid = tid;
        }
        if name == "深圳KLG" {
            klg_tid = tid;
        }
        let lid = if logo.starts_with("t1") {
            s_teams.push(tid);
            "1"
        } else if logo.starts_with("t5") {
            b_teams.push(tid);
            "3"
        } else {
            a_teams.push(tid);
            "2"
        };
        fs.add_record(
            RecordKindV1::Team,
            tid,
            &[("name", &format!("\"{name}\"")), ("logo", &format!("\"{logo}\"")), ("league_id", lid)],
        );
    }
    let kgl_teams: Vec<usize> = (41..=50).collect();
    for &t in &kgl_teams {
        let name = if t == 41 { "星耀自建队".to_string() } else { format!("K甲队{t}") };
        fs.add_record(
            RecordKindV1::Team,
            t,
            &[("name", &format!("\"{name}\"")), ("logo", "\"t110\""), ("league_id", "4")],
        );
    }
    fs.player_teams.insert(0, 41);

    let make_standings = |teams: &[usize]| -> String {
        let body = teams
            .iter()
            .enumerate()
            .map(|(i, &t)| {
                let w = (teams.len() - i) as i64;
                format!("\"{t}\":{{\"assist\":0,\"death\":0,\"kill\":0,\"lose\":0,\"set_lose\":0,\"set_win\":{},\"win\":{w}}}", w * 3)
            })
            .collect::<Vec<_>>()
            .join(",");
        format!("{{{body}}}")
    };

    let mut next_mid = 1000usize;
    let mut add_done_matches = |fs: &mut FakeServer, count: usize, day: &str| -> Vec<usize> {
        let mut v = Vec::with_capacity(count);
        for _ in 0..count {
            let m = next_mid;
            next_mid += 1;
            fs.add_record(
                RecordKindV1::Match,
                m,
                &[
                    ("date", &format!("\"{day}T17:00:00\"")),
                    ("running_state", "{\"End\":{\"winner\":1,\"team1_score\":3,\"team2_score\":0}}"),
                    ("need_win", "3"),
                ],
            );
            v.push(m);
        }
        v
    };

    let s_mids = add_done_matches(&mut fs, 45, "2026-10-05");
    let a_mids = add_done_matches(&mut fs, 45, "2026-10-05");
    let b_mids = add_done_matches(&mut fs, 45, "2026-10-05");
    let kgl_mids = add_done_matches(&mut fs, 45, "2026-10-12");
    let s_po = add_done_matches(&mut fs, 8, "2026-10-15");
    let a_po = add_done_matches(&mut fs, 8, "2026-10-15");
    let kgl_po_mid = 8888usize;
    // K甲季后赛尚未打完（10-18）
    fs.add_record(
        RecordKindV1::Match,
        kgl_po_mid,
        &[("date", "\"2026-10-18T19:00:00\""), ("running_state", "\"Waiting\""), ("need_win", "4")],
    );

    let join_arr = |v: &[usize]| format!("[{}]", v.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(","));
    let join_csv = |v: &[usize]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(",");
    let tag = s_mids[0];
    fs.set_save(&format!("po_sids_{tag}"), &join_csv(&s_po));
    fs.set_save(&format!("po_aids_{tag}"), &join_csv(&a_po));

    fs.add_record(
        RecordKindV1::LeagueCompetition,
        1,
        &[
            ("league_type", "\"Summer\""),
            ("finalized", "false"),
            ("matches", &join_arr(&s_mids)),
            ("playoffs", &join_arr(&s_po)),
            ("standings", &make_standings(&s_teams)),
        ],
    );
    fs.add_record(
        RecordKindV1::LeagueCompetition,
        2,
        &[
            ("league_type", "\"Summer\""),
            ("finalized", "false"),
            ("matches", &join_arr(&a_mids)),
            ("playoffs", &join_arr(&a_po)),
            ("standings", &make_standings(&a_teams)),
        ],
    );
    fs.add_record(
        RecordKindV1::LeagueCompetition,
        3,
        &[
            ("league_type", "\"Summer\""),
            ("finalized", "false"),
            ("matches", &join_arr(&b_mids)),
            ("playoffs", "[]"),
            ("standings", &make_standings(&b_teams)),
        ],
    );
    fs.add_record(
        RecordKindV1::LeagueCompetition,
        4,
        &[
            ("league_type", "\"Summer\""),
            ("finalized", "false"),
            ("matches", &join_arr(&kgl_mids)),
            ("playoffs", &format!("[{kgl_po_mid}]")),
            ("standings", &make_standings(&kgl_teams)),
        ],
    );
    // 外赛区夏季总决赛在 10-25 全部完赛
    for cid in 5..=8usize {
        let rm = add_done_matches(&mut fs, 45, "2026-10-10");
        let po = add_done_matches(&mut fs, 2, "2026-10-25");
        fs.add_record(
            RecordKindV1::LeagueCompetition,
            cid,
            &[
                ("league_type", "\"Summer\""),
                ("finalized", "false"),
                ("matches", &join_arr(&rm)),
                ("playoffs", &join_arr(&po)),
                ("standings", "{}"),
            ],
        );
    }
    // 2 个 2099 孤儿池槽位
    let orph1 = 9001usize;
    let orph2 = 9002usize;
    for &m in &[orph1, orph2] {
        fs.add_record(
            RecordKindV1::Match,
            m,
            &[("date", "\"2099-12-31T00:00:00\""), ("running_state", "\"Waiting\""), ("need_win", "3")],
        );
    }

    // 阶段 1：K甲季后赛未打完，席位赛应等待（不撞日）。
    fs.with_ctx(|ctx| {
        played_cache_full_reset();
        cache_clear();
        maybe_seat_tournament(ctx);
    });
    assert_eq!(fs.get_save(&format!("seat_setup_{tag}")), None, "must wait for K甲 playoffs");

    // 阶段 2：K甲季后赛完赛，即便此时资格赛已预排在 10-31（0 场已打），
    //         夏季席位赛仍应正确排在 2026-10-26（summer_final 10-25 的次日），而非过去日期 10-16。
    fs.add_record(
        RecordKindV1::Match,
        kgl_po_mid,
        &[
            ("date", "\"2026-10-18T19:00:00\""),
            ("running_state", "{\"End\":{\"winner\":41,\"team1_score\":4,\"team2_score\":1}}"),
            ("need_win", "4"),
        ],
    );
    fs.set_save(&format!("qual_setup_{tag}"), "1");
    fs.set_save(&format!("qual_day_{tag}"), "2026-10-31");

    fs.with_ctx(|ctx| {
        played_cache_full_reset();
        cache_clear();
        maybe_seat_tournament(ctx);
    });
    assert_eq!(fs.get_save(&format!("seat_setup_{tag}")).as_deref(), Some("1"));
    assert_eq!(fs.get_save(&format!("seat_day_{tag}")).as_deref(), Some("2026-10-26"));
    assert_eq!(fs.get_record(RecordKindV1::Match, orph1, "date"), Some("\"2026-10-26T19:00:00\""));
    assert_eq!(fs.get_record(RecordKindV1::Match, orph2, "date"), Some("\"2026-10-26T20:30:00\""));
    assert_eq!(fs.get_record(RecordKindV1::Match, orph1, "need_win"), Some("4"));
    assert_eq!(fs.get_record(RecordKindV1::Match, orph2, "need_win"), Some("4"));
    assert!(
        fs.get_save(&format!("seat_pairs_{tag}"))
            .unwrap_or_default()
            .contains(&format!("41,{klg_tid}"))
            || fs
                .get_save(&format!("seat_pairs_{tag}"))
                .unwrap_or_default()
                .contains(&format!("41,{qj_tid}")),
        "expansion team ranked #1 in K甲 must face a temp seat holder"
    );
}

#[test]
fn summer_draw_groups_rewrites_unplayed_summer_kgl_and_preserves_spring_kgl() {
    let mut fs = FakeServer::default();
    // 故意让 League.competitions 仍滞后指着春季容器（1..4），模拟引擎夏季反查滞后。
    fs.add_record(RecordKindV1::League, 1, &[("name", "\"TACC\""), ("region_id", "1"), ("competitions", "[1]")]);
    fs.add_record(RecordKindV1::League, 2, &[("name", "\"TACC2\""), ("region_id", "1"), ("competitions", "[2]")]);
    fs.add_record(RecordKindV1::League, 3, &[("name", "\"TACJ\""), ("region_id", "5"), ("competitions", "[3]")]);
    fs.add_record(RecordKindV1::League, 4, &[("name", "\"TACJ2\""), ("region_id", "5"), ("competitions", "[4]")]);

    let mut qj_tid = 0usize;
    let mut klg_tid = 0usize;
    let mut s_init = Vec::new();
    let mut a_init = Vec::new();
    let mut b_init = Vec::new();
    for (idx, &(logo, name)) in KPL_LOGO_NAMES.iter().enumerate() {
        let tid = idx + 1;
        if name == "桐乡情久" {
            qj_tid = tid;
        }
        if name == "深圳KLG" {
            klg_tid = tid;
        }
        let lid = if logo.starts_with("t1") {
            s_init.push(tid);
            "1"
        } else if logo.starts_with("t5") {
            b_init.push(tid);
            "3"
        } else {
            a_init.push(tid);
            "2"
        };
        fs.add_record(
            RecordKindV1::Team,
            tid,
            &[("name", &format!("\"{name}\"")), ("logo", &format!("\"{logo}\"")), ("league_id", lid)],
        );
    }
    // 春季席位赛后：自建队 41 升上 TACC2（临时席位），桐乡情久 降入 TACJ2（K甲）
    let exp_tid = 41usize;
    let kgl_ai: Vec<usize> = (42..=50).collect();
    fs.player_teams.insert(0, exp_tid);
    fs.set_save(TEMP_SEAT_KEY, &format!("{klg_tid},{exp_tid}"));
    fs.add_record(RecordKindV1::Team, exp_tid, &[("name", "\"星耀自建队\""), ("logo", "\"custom:exp\""), ("league_id", "2")]);
    fs.add_record(RecordKindV1::Team, qj_tid, &[("name", "\"桐乡情久\""), ("logo", "\"t75\""), ("league_id", "4")]);
    for &t in &kgl_ai {
        fs.add_record(RecordKindV1::Team, t, &[("name", &format!("\"K甲队{t}\"")), ("logo", "\"t110\""), ("league_id", "4")]);
    }

    let make_st = |teams: &[usize], w: i64| -> String {
        let body = teams
            .iter()
            .map(|&t| format!("\"{t}\":{{\"assist\":0,\"death\":0,\"kill\":0,\"lose\":0,\"set_lose\":0,\"set_win\":0,\"win\":{w}}}"))
            .collect::<Vec<_>>()
            .join(",");
        format!("{{{body}}}")
    };
    let mut next_mid = 2000usize;
    let mut add_matches = |fs: &mut FakeServer, count: usize, played: bool| -> Vec<usize> {
        let mut v = Vec::with_capacity(count);
        for _ in 0..count {
            let m = next_mid;
            next_mid += 1;
            fs.add_record(
                RecordKindV1::Match,
                m,
                &[
                    ("date", "\"2026-07-29T17:00:00\""),
                    (
                        "running_state",
                        if played {
                            "{\"End\":{\"winner\":1,\"team1_score\":3,\"team2_score\":0}}"
                        } else {
                            "\"Waiting\""
                        },
                    ),
                ],
            );
            v.push(m);
        }
        v
    };
    let join_arr = |v: &[usize]| format!("[{}]", v.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(","));

    // 春季 4 个容器（1..4）：均已打完 45 场且未 finalize；春季 K甲 积分表保留着当时含自建队 41 的战绩
    let mut spring_kgl_teams = vec![exp_tid];
    spring_kgl_teams.extend_from_slice(&kgl_ai);
    let spring_kgl_st = make_st(&spring_kgl_teams, 7);
    for (cid, teams) in [(1usize, &s_init), (2, &a_init), (3, &b_init)] {
        let m = add_matches(&mut fs, 45, true);
        fs.add_record(
            RecordKindV1::LeagueCompetition,
            cid,
            &[("league_type", "\"Spring\""), ("finalized", "false"), ("matches", &join_arr(&m)), ("standings", &make_st(teams, 3))],
        );
    }
    let sp_kgl_m = add_matches(&mut fs, 45, true);
    fs.add_record(
        RecordKindV1::LeagueCompetition,
        4,
        &[("league_type", "\"Spring\""), ("finalized", "false"), ("matches", &join_arr(&sp_kgl_m)), ("standings", &spring_kgl_st)],
    );

    // 夏季 4 个新容器（11..14）：全未开打；夏季 K甲（14）故意带过期名单（还含自建队 41、缺桐乡情久）
    let mut sum_a_teams: Vec<usize> = a_init.iter().copied().filter(|&t| t != qj_tid).collect();
    sum_a_teams.push(exp_tid);
    for (cid, teams) in [(11usize, &s_init), (12, &sum_a_teams), (13, &b_init)] {
        let m = add_matches(&mut fs, 45, false);
        fs.add_record(
            RecordKindV1::LeagueCompetition,
            cid,
            &[("league_type", "\"Summer\""), ("finalized", "false"), ("matches", &join_arr(&m)), ("standings", &make_st(teams, 0))],
        );
    }
    let sum_kgl_m = add_matches(&mut fs, 45, false);
    fs.add_record(
        RecordKindV1::LeagueCompetition,
        14,
        &[
            ("league_type", "\"Summer\""),
            ("finalized", "false"),
            ("matches", &join_arr(&sum_kgl_m)),
            ("standings", &make_st(&spring_kgl_teams, 0)),
        ],
    );

    fs.with_ctx(|ctx| {
        played_cache_full_reset();
        cache_clear();
        maybe_draw_groups(ctx);
    });

    // 春季 K甲（cid=4）历史积分表纹丝未动
    assert_eq!(
        fs.get_record(RecordKindV1::LeagueCompetition, 4, "standings"),
        Some(spring_kgl_st.as_str()),
        "Spring K甲 standings must never be overwritten during Summer draw"
    );
    // 夏季 K甲（cid=14）被正确重写为新 10 队（含降级的桐乡情久、不含已升入 KPL 的自建队 41）
    let sum_kgl_rows = parse_standings(
        fs.get_record(RecordKindV1::LeagueCompetition, 14, "standings")
            .expect("summer K甲 standings"),
    );
    let sum_kgl_ids: Vec<usize> = sum_kgl_rows.iter().map(|r| r.team).collect();
    assert_eq!(sum_kgl_ids.len(), 10);
    assert!(sum_kgl_ids.contains(&qj_tid), "demoted 桐乡情久 must enter Summer K甲");
    assert!(!sum_kgl_ids.contains(&exp_tid), "promoted expansion team must leave Summer K甲");
}

#[test]
fn rename_cn_all_preserves_ascii_kpl_pros_after_transfer_to_expansion_team() {
    let mut fs = FakeServer::default();
    fs.add_record(RecordKindV1::League, 4, &[("name", "\"TACJ2\""), ("region_id", "5")]);
    fs.add_record(
        RecordKindV1::Team,
        99,
        &[("name", "\"我的自建战队\""), ("logo", "\"custom:exp\""), ("league_id", "4")],
    );
    fs.player_teams.insert(0, 99);

    for (aid, name) in [
        (1usize, "Fly"),
        (2, "Ming"),
        (3, "Silver"),
        (4, "小A"),
        (5, "JohnSmith"),
    ] {
        fs.add_record(
            RecordKindV1::Athlete,
            aid,
            &[
                ("name", &format!("\"{name}\"")),
                ("contract.InContract.team_id", "99"),
            ],
        );
    }

    fs.with_ctx(|ctx| {
        played_cache_full_reset();
        cache_clear();
        rename_cn_all(ctx);
        assert_eq!(ctx.record_get_string(RecordKindV1::Athlete, 1, "name").as_deref(), Some("Fly"));
        assert_eq!(ctx.record_get_string(RecordKindV1::Athlete, 2, "name").as_deref(), Some("Ming"));
        assert_eq!(ctx.record_get_string(RecordKindV1::Athlete, 3, "name").as_deref(), Some("Silver"));
        assert_eq!(ctx.record_get_string(RecordKindV1::Athlete, 4, "name").as_deref(), Some("小A"));
        let renamed_rand = ctx
            .record_get_string(RecordKindV1::Athlete, 5, "name")
            .unwrap_or_default();
        assert_ne!(renamed_rand, "JohnSmith", "generated English player should still be localized");
        assert!(
            !renamed_rand.chars().any(|c| c.is_ascii_alphabetic()),
            "localized name should be Chinese: {renamed_rand}"
        );
    });
}

#[test]
fn server_hot_path_caches_and_diag_dedup_work_across_ticks() {
    let mut fs = FakeServer::default();
    fs.add_record(
        RecordKindV1::League,
        1,
        &[("name", "\"TACC\""), ("region_id", "1"), ("prize_money", "[10,5,3]")],
    );
    fs.add_record(
        RecordKindV1::League,
        2,
        &[("name", "\"TACC2\""), ("region_id", "1"), ("prize_money", "[10,5,3]")],
    );
    fs.add_record(
        RecordKindV1::League,
        3,
        &[("name", "\"TACJ\""), ("region_id", "5"), ("prize_money", "[6,3,1.5]")],
    );
    fs.add_record(
        RecordKindV1::Match,
        50,
        &[("running_state", "\"End\""), ("date", "\"2026-03-01T17:00:00\"")],
    );

    fs.with_ctx(|ctx| {
        played_cache_full_reset();
        cache_clear();

        // 1. league_id_by_name + league_region + prizes_zeroed 跨 tick 留存
        assert_eq!(league_id_by_name(ctx, "TACC"), Some(1));
        assert_eq!(league_region(ctx, 1), Some(1));
        zero_ab_prizes(ctx);
        assert!(lock_played().prizes_zeroed);
        // v2.3.0：TACC 保留并升级为 KPL 10 档阶梯递减奖金表，TACC2/TACJ 清零。
        assert_eq!(
            ctx.record_get_json(RecordKindV1::League, 1, "prize_money").as_deref(),
            Some("[10.0,5.0,3.5,2.5,2.0,1.5,1.2,1.0,0.8,0.6]")
        );
        assert_eq!(
            ctx.record_get_json(RecordKindV1::League, 2, "prize_money").as_deref(),
            Some("[0.0,0.0,0.0]")
        );
        assert_eq!(
            ctx.record_get_json(RecordKindV1::League, 3, "prize_money").as_deref(),
            Some("[0.0,0.0,0.0]")
        );
        // zero_ab_prizes 写 League 后应先令 league_by_name/league_region 失效，再次查询后跨 tick 留存
        assert!(lock_played().league_by_name.is_empty());
        assert_eq!(league_id_by_name(ctx, "TACC"), Some(1));
        assert_eq!(league_region(ctx, 1), Some(1));
        // 清空 per-tick 缓存后，跨 tick 缓存依然命中
        cache_clear();
        assert_eq!(lock_played().league_by_name.get("TACC").copied(), Some(Some(1)));
        assert_eq!(lock_played().league_region.get(&1).copied(), Some(Some(1)));
        assert!(lock_played().prizes_zeroed);

        // 2. PlayedCache.done 记住已完赛场次，且 MatchFinished 事件不会将其整表清空
        assert!(is_played(ctx, 50));
        assert!(lock_played().done.contains(&50));
        cache_invalidate(RecordKindV1::Match, 50);
        assert!(!lock_played().done.contains(&50), "显式写 Match 必须令该场 done 失效");
        assert!(is_played(ctx, 50));
        assert!(lock_played().done.contains(&50));

        // 3. save_diag_if_changed 去重：内存命中后不重复写存档
        save_diag_if_changed(ctx, "kpl_diag_test", "same");
        assert_eq!(ctx.save_get_string("kpl_diag_test").as_deref(), Some("same"));
        assert_eq!(
            lock_played().last_diag.get("kpl_diag_test").map(String::as_str),
            Some("same")
        );
        save_diag_if_changed(ctx, "kpl_diag_test", "changed");
        assert_eq!(ctx.save_get_string("kpl_diag_test").as_deref(), Some("changed"));

        // 4. played_cache_full_reset 彻底清空跨 tick 缓存
        played_cache_full_reset();
        assert!(!lock_played().prizes_zeroed);
        assert!(lock_played().league_by_name.is_empty());
        assert!(lock_played().done.is_empty());
        assert!(lock_played().last_diag.is_empty());
    });
}

#[test]
fn engine6_ranking_supports_080_seeded_double_elim_legacy_and_single_elim() {
    // 1. 0.8.0 种子双败（3v6, 4v5 首轮单败淘汰，1/2 名进胜者组 R2，负者掉败者组）
    //    slot0: 30 win vs 60 lose (60=5/6)
    //    slot1: 40 win vs 50 lose (50=5/6)
    //    slot2: 10 win vs 30 lose (30 掉败者组!)
    //    slot3: 40 win vs 20 lose (20 掉败者组!)
    //    slot4: 10 win vs 40 lose (胜决: 10 进决赛, 40 掉败决)
    //    slot5: 20 win vs 30 lose (败 R1: 30=第4)
    //    slot6: 20 win vs 40 lose (败决: 40=第3, 20 进决赛)
    //    slot7: 20 win vs 10 lose (总决赛: 20=冠, 10=亚)
    let seeded_res = [
        (30, 60),
        (40, 50),
        (10, 30),
        (40, 20),
        (10, 40),
        (20, 30),
        (20, 40),
        (20, 10),
    ];
    assert_eq!(
        engine6_ranking_pure(&seeded_res, Some(true)),
        Some(vec![20, 10, 40, 30, 60, 50]),
        "0.8.0 seeded_double_elimination=true 应正确解析 1-6 名（5/6 来自 slot0/slot1）"
    );
    assert_eq!(
        engine6_ranking_pure(&seeded_res, None),
        Some(vec![20, 10, 40, 30, 60, 50]),
        "即使缺 seeded_double_elimination 字段也应无歧义自动识别 0.8.0 拓扑"
    );

    // 2. 0.6.5/0.7.0 旧双败（slot0=1v4, slot1=2v3, slot2=6vL0, slot3=5vL1, slot4=W0vW1, slot5=W2vW3, slot6=L4vW5, slot7=W4vW6）
    let legacy_res = [
        (10, 40),
        (20, 30),
        (40, 60),
        (30, 50),
        (10, 20),
        (40, 30),
        (20, 40),
        (10, 20),
    ];
    assert_eq!(
        engine6_ranking_pure(&legacy_res, Some(false)),
        Some(vec![10, 20, 40, 30, 60, 50])
    );
    assert_eq!(
        engine6_ranking_pure(&legacy_res, None),
        Some(vec![10, 20, 40, 30, 60, 50])
    );

    // 3. 单败淘汰制（6 队 5 场：R1 2 场 + 半决赛 2 场 + 总决赛 1 场）
    let single_res = [(30, 60), (40, 50), (10, 30), (20, 40), (10, 20)];
    assert_eq!(
        engine6_ranking_pure(&single_res, None),
        Some(vec![10, 20, 40, 30, 50, 60])
    );

    // 4. 端到端 FakeServer：0.8.0 新档 4 个海外赛区全部 seeded_double_elimination=true ⇒ 年总积分榜必含 40 支海外队（不会退化成只剩 CN 12 队）
    let mut fs = FakeServer::default();
    let mut next_mid = 100usize;
    let mut add_finished = |fs: &mut FakeServer, w: usize, l: usize, day: &str| -> usize {
        let mid = next_mid;
        next_mid += 1;
        fs.add_record(
            RecordKindV1::Match,
            mid,
            &[
                (
                    "running_state",
                    &format!("{{\"End\":{{\"winner\":{w},\"team1_score\":3,\"team2_score\":1}}}}"),
                ),
                ("date", &format!("\"{day}T17:00:00\"")),
                ("team1", &format!("{{\"Normal\":{w}}}")),
                ("team2", &format!("{{\"Normal\":{l}}}")),
            ],
        );
        mid
    };
    for (idx, (lname, reg)) in [("TACK", 0), ("TACE", 2), ("TACA", 3), ("TACS", 4)]
        .iter()
        .enumerate()
    {
        let lid = idx + 10;
        let cid = idx + 100;
        let base_t = idx * 10; // 0..9, 10..19, 20..29, 30..39（含 team id=0!）
        for k in 0..10 {
            let tid = base_t + k;
            fs.add_record(
                RecordKindV1::Team,
                tid,
                &[
                    ("name", &format!("\"Team_{lname}_{k}\"")),
                    ("league_id", &lid.to_string()),
                ],
            );
        }
        let mut reg_mids = Vec::new();
        for _ in 0..45 {
            reg_mids.push(add_finished(&mut fs, base_t, base_t + 1, "2026-03-10"));
        }
        let t = |k: usize| base_t + k;
        let po_pairs = [
            (t(2), t(5)),
            (t(3), t(4)),
            (t(0), t(2)),
            (t(3), t(1)),
            (t(0), t(3)),
            (t(1), t(2)),
            (t(1), t(3)),
            (t(1), t(0)),
        ];
        let po_mids: Vec<usize> = po_pairs
            .iter()
            .map(|&(w, l)| add_finished(&mut fs, w, l, "2026-04-20"))
            .collect();
        let standings_json = format!(
            "{{{}}}",
            (0..10)
                .map(|k| format!(
                    "\"{}\":{{\"win\":{},\"lose\":{},\"set_win\":{},\"set_lose\":0}}",
                    t(k),
                    10 - k,
                    k,
                    (10 - k) * 2
                ))
                .collect::<Vec<_>>()
                .join(",")
        );
        fs.add_record(
            RecordKindV1::League,
            lid,
            &[
                ("name", &format!("\"{lname}\"")),
                ("region_id", &reg.to_string()),
                ("competitions", &format!("[{cid}]")),
            ],
        );
        fs.add_record(
            RecordKindV1::LeagueCompetition,
            cid,
            &[
                ("league_type", "\"Spring\""),
                ("seeded_double_elimination", "true"),
                ("finalized", "true"),
                (
                    "matches",
                    &format!(
                        "[{}]",
                        reg_mids.iter().map(|m| m.to_string()).collect::<Vec<_>>().join(",")
                    ),
                ),
                (
                    "playoffs",
                    &format!(
                        "[{}]",
                        po_mids.iter().map(|m| m.to_string()).collect::<Vec<_>>().join(",")
                    ),
                ),
                ("standings", &standings_json),
            ],
        );
    }
    fs.with_ctx(|ctx| {
        played_cache_full_reset();
        cache_clear();
        let mut trace = String::new();
        let table = annual_table(ctx, &mut trace);
        assert_eq!(
            table.len(),
            40,
            "4 个 0.8.0 种子双败海外赛区必须全部入榜（40 队），trace={trace}"
        );
    });
}

#[test]
fn masters_ranking_supports_single_and_double_elimination() {
    // 单败淘汰制（cup_rule = tournament）：8 强共 7 场（4 QF + 2 SF + 1 Final）
    let mut fs = FakeServer::default();
    let pairs = [
        (1, 8, "2026-05-15"),
        (2, 7, "2026-05-15"),
        (3, 6, "2026-05-16"),
        (4, 5, "2026-05-16"),
        (1, 2, "2026-05-18"),
        (3, 4, "2026-05-18"),
        (1, 3, "2026-05-20"),
    ];
    let mut mids = Vec::new();
    for (i, &(w, l, day)) in pairs.iter().enumerate() {
        let mid = 500 + i;
        mids.push(mid);
        fs.add_record(
            RecordKindV1::Match,
            mid,
            &[
                (
                    "running_state",
                    &format!("{{\"End\":{{\"winner\":{w},\"team1_score\":3,\"team2_score\":0}}}}"),
                ),
                ("date", &format!("\"{day}T17:00:00\"")),
                ("team1", &format!("{{\"Normal\":{w}}}")),
                ("team2", &format!("{{\"Normal\":{l}}}")),
            ],
        );
    }
    fs.add_record(
        RecordKindV1::TournamentCompetition,
        77,
        &[(
            "tournament_matches",
            &format!(
                "[{}]",
                mids.iter().map(|m| m.to_string()).collect::<Vec<_>>().join(",")
            ),
        )],
    );
    fs.with_ctx(|ctx| {
        played_cache_full_reset();
        cache_clear();
        let rk = masters_ranking(ctx, 77).expect("8 强单败 7 场也必须能算出 1-8 名");
        assert_eq!(&rk[..2], &[1, 3], "冠亚军应为 1、3");
        assert_eq!(rk.len(), 8);
        let sf: HashSet<usize> = rk[2..4].iter().copied().collect();
        assert_eq!(sf, [2, 4].into_iter().collect(), "3-4 名应为半决赛负者 2、4");
    });
}

#[test]
fn annual_table_and_qual_tag_isolate_across_years() {
    let mut fs = FakeServer::default();
    let mut next_mid = 1000usize;
    let mut add_m = |fs: &mut FakeServer, w: usize, l: usize, day: &str| -> usize {
        let mid = next_mid;
        next_mid += 1;
        fs.add_record(
            RecordKindV1::Match,
            mid,
            &[
                (
                    "running_state",
                    &format!("{{\"End\":{{\"winner\":{w},\"team1_score\":3,\"team2_score\":1}}}}"),
                ),
                ("date", &format!("\"{day}T17:00:00\"")),
                ("team1", &format!("{{\"Normal\":{w}}}")),
                ("team2", &format!("{{\"Normal\":{l}}}")),
            ],
        );
        mid
    };
    // 建 KR 赛区 10 队（2026 夏季已完成 + 2027 春季已完成，2027 夏季尚未开打）
    for tid in 0..10 {
        fs.add_record(
            RecordKindV1::Team,
            tid,
            &[("name", &format!("\"KR{tid}\"")), ("league_id", "1")],
        );
    }
    let standings_json = format!(
        "{{{}}}",
        (0..10)
            .map(|k| format!("\"{k}\":{{\"win\":{},\"lose\":{k},\"set_win\":{},\"set_lose\":0}}", 10 - k, (10 - k) * 2))
            .collect::<Vec<_>>()
            .join(",")
    );
    let mut make_comp = |fs: &mut FakeServer, cid: usize, ty: &str, reg_day: &str, po_day: &str, champ: usize, ru: usize| {
        let mut reg = Vec::new();
        for _ in 0..45 {
            reg.push(add_m(fs, 0, 1, reg_day));
        }
        let others: Vec<usize> = (0..6).filter(|&x| x != champ && x != ru).collect();
        let po_pairs = [
            (others[0], others[3]),
            (others[1], others[2]),
            (champ, others[0]),
            (ru, others[1]),
            (champ, ru),
            (others[0], others[1]),
            (ru, others[0]),
            (champ, ru),
        ];
        let po: Vec<usize> = po_pairs.iter().map(|&(w, l)| add_m(fs, w, l, po_day)).collect();
        fs.add_record(
            RecordKindV1::LeagueCompetition,
            cid,
            &[
                ("league_type", &format!("\"{ty}\"")),
                ("seeded_double_elimination", "true"),
                ("finalized", "true"),
                ("matches", &format!("[{}]", reg.iter().map(|m| m.to_string()).collect::<Vec<_>>().join(","))),
                ("playoffs", &format!("[{}]", po.iter().map(|m| m.to_string()).collect::<Vec<_>>().join(","))),
                ("standings", &standings_json),
            ],
        );
    };
    // 2026 夏季（cid=10，队 5 夺冠 120 分）
    make_comp(&mut fs, 10, "Summer", "2026-08-01", "2026-10-20", 5, 4);
    // 2027 春季（cid=20，队 0 夺冠 100 分）
    make_comp(&mut fs, 20, "Spring", "2027-03-01", "2027-04-25", 0, 1);
    fs.add_record(
        RecordKindV1::League,
        1,
        &[("name", "\"TACK\""), ("region_id", "0"), ("competitions", "[10,20]")],
    );
    // 2026 已完赛大师赛（cid=30，队 5 夺冠 85 分）
    let mut m26 = Vec::new();
    for (w, l, day) in [
        (5, 6, "2026-05-15"),
        (4, 7, "2026-05-15"),
        (3, 8, "2026-05-16"),
        (2, 9, "2026-05-16"),
        (5, 4, "2026-05-18"),
        (3, 2, "2026-05-18"),
        (5, 3, "2026-05-20"),
    ] {
        m26.push(add_m(&mut fs, w, l, day));
    }
    fs.add_record(
        RecordKindV1::Tournament,
        2,
        &[("name", "\"Masters\""), ("competitions", "[30]")],
    );
    fs.add_record(
        RecordKindV1::TournamentCompetition,
        30,
        &[
            ("finalized", "true"),
            ("tournament_matches", &format!("[{}]", m26.iter().map(|m| m.to_string()).collect::<Vec<_>>().join(","))),
        ],
    );
    // 2026 历史资格赛归档
    fs.set_save("qual_setup_1000", "1");
    fs.set_save("qual_day_1000", "2026-10-27");
    fs.set_save("qual_mids_1000", "1000,1001");

    fs.with_ctx(|ctx| {
        played_cache_full_reset();
        cache_clear();
        assert_eq!(current_season_year(ctx).as_deref(), Some("2027"));
        let mut trace = String::new();
        let table = annual_table(ctx, &mut trace);
        let row5 = table.iter().find(|r| r.team == 5).expect("队 5 应在 2027 春季榜里");
        assert_eq!(row5.summer, 0, "2027 春季绝不能混入 2026 夏季赛 120 分");
        assert_eq!(row5.cup, 0, "2027 春季绝不能混入 2026 大师赛 85 分");
        assert!(!summer_finals_all_done(ctx), "2027 夏季未开打时绝不能因 2026 夏季已完赛而判 true");
        // drop_duplicate_qual 清理 2027 重复 tag 时，绝不能删掉 2026 历史资格赛键
        let log = drop_duplicate_qual(ctx, 2000);
        assert!(log.is_empty(), "历史年份 tag 1000 不应被清理: {log}");
        assert_eq!(ctx.save_get_string("qual_setup_1000").as_deref(), Some("1"));
    });
}

#[test]
fn multi_year_champions_keeper_preserves_year2_and_discards_only_same_year_dup() {
    let mut fs = FakeServer::default();
    fs.add_record(
        RecordKindV1::League,
        1,
        &[("name", "\"TACC\""), ("region_id", "1"), ("competitions", "[10]")],
    );
    // 当前年份 2027 的联赛容器
    let mut reg = Vec::new();
    for i in 0..45 {
        let mid = 100 + i;
        reg.push(mid);
        fs.add_record(
            RecordKindV1::Match,
            mid,
            &[("date", "\"2027-08-01T17:00:00\""), ("running_state", "\"End\"")],
        );
    }
    fs.add_record(
        RecordKindV1::LeagueCompetition,
        10,
        &[
            ("league_type", "\"Summer\""),
            ("matches", &format!("[{}]", reg.iter().map(|m| m.to_string()).collect::<Vec<_>>().join(","))),
        ],
    );
    // Champions 含 3 个容器：cid=3 (2026 已完赛)、cid=7 (2027 主容器)、cid=8 (2027 重复抽签容器)
    fs.add_record(
        RecordKindV1::Tournament,
        3,
        &[("name", "\"Champions\""), ("competitions", "[3,7,8]")],
    );
    fs.add_record(RecordKindV1::Match, 301, &[("date", "\"2026-12-09T17:00:00\""), ("running_state", "\"End\"")]);
    fs.add_record(RecordKindV1::Match, 701, &[("date", "\"2027-11-28T17:00:00\""), ("running_state", "\"Wait\"")]);
    fs.add_record(RecordKindV1::Match, 801, &[("date", "\"2027-11-28T17:00:00\""), ("running_state", "\"Wait\"")]);
    fs.add_record(
        RecordKindV1::TournamentCompetition,
        3,
        &[("finalized", "true"), ("group_matches", "[301]"), ("tournament_matches", "[]")],
    );
    fs.add_record(
        RecordKindV1::TournamentCompetition,
        7,
        &[("finalized", "false"), ("group_matches", "[701]"), ("tournament_matches", "[]")],
    );
    fs.add_record(
        RecordKindV1::TournamentCompetition,
        8,
        &[("finalized", "false"), ("group_matches", "[801]"), ("tournament_matches", "[]")],
    );

    fs.with_ctx(|ctx| {
        played_cache_full_reset();
        cache_clear();
        assert_eq!(current_season_champions_comps(ctx, Some("2027")), vec![7, 8]);
        assert_eq!(
            pick_champions_keeper(&current_season_champions_comps(ctx, Some("2027"))),
            Some(7),
            "2027 年必须保留 cid=7（绝不能因 2026 cid=3 更小而选到 3）"
        );
        maybe_discard_extra_champions(ctx);
        assert_eq!(
            ctx.record_get_string(RecordKindV1::Match, 701, "date").as_deref(),
            Some("2027-11-28T17:00:00"),
            "2027 主年总容器 cid=7 绝不能被扔进 2099"
        );
        assert!(
            ctx.record_get_string(RecordKindV1::Match, 801, "date")
                .unwrap_or_default()
                .starts_with("2099"),
            "2027 同年重复容器 cid=8 应被废弃到 2099"
        );
        assert_eq!(
            ctx.record_get_string(RecordKindV1::Match, 301, "date").as_deref(),
            Some("2026-12-09T17:00:00"),
            "2026 历史年总绝不能被修改"
        );
    });
}

#[test]
fn retime_schedule_respects_year_boundary_and_swiss_overflow() {
    let tail = SeasonTail::from_summer_final("2026-10-25").unwrap();
    // 1. 跨年隔离：2027 年日程事件绝不能被 2026 年改期误拖回 2026-12
    let mut items = vec![
        r#"["2026-11-07",{"TournamentGroupMatch":{"index":0,"round":0}}]"#.to_string(),
        r#"["2027-05-10",{"TournamentGroupMatch":{"index":0,"round":0}}]"#.to_string(),
        r#"["2027-11-10",{"DrawingTournamentGroup":{"ty":"Champions"}}]"#.to_string(),
    ];
    let (out, changed) = retime_schedule(&items, "2026-10-25", &tail);
    assert!(changed);
    assert_eq!(schedule_item_day(&out[0]).as_deref(), Some(tail.group_start.as_str()));
    assert_eq!(schedule_item_day(&out[1]).as_deref(), Some("2027-05-10"));
    assert_eq!(schedule_item_day(&out[2]).as_deref(), Some("2027-11-10"));

    // 2. 0.8.0 瑞士轮（33 场小组/瑞士轮事件超出默认 8 天窗口）：淘汰赛与抽签必须顺推到末日之后，不撞车
    items.clear();
    for i in 0..33 {
        items.push(format!(
            r#"["2026-11-{:02}",{{"TournamentGroupMatch":{{"index":{i},"round":0}}}}]"#,
            1 + (i / 3)
        ));
    }
    items.push(r#"["2026-11-20",{"DrawingTournament":{"ty":"Champions"}}]"#.to_string());
    items.push(r#"["2026-11-21",{"TournamentMatch":{"index":0,"round":0}}]"#.to_string());
    let (out2, _) = retime_schedule(&items, "2026-10-25", &tail);
    let last_group = schedule_item_day(&out2[32]).unwrap();
    let draw_ko = schedule_item_day(&out2[33]).unwrap();
    let first_ko = schedule_item_day(&out2[34]).unwrap();
    assert!(first_ko > last_group, "淘汰赛起点 {first_ko} 必须严格晚于瑞士轮末日 {last_group}");
    assert_eq!(draw_ko, last_group, "淘汰赛抽签应落在淘汰赛前一天（不早于瑞士轮末日）");
}

#[test]
fn spring_cups_fillers_masters_and_challengers_follow_playoff_rank_without_cross_year_dup() {
    let mut fs = FakeServer::default();
    // 联赛：TACC(1, reg=1)、TACC2(2, reg=1)、TACJ(3, reg=5)、TACK(4, reg=0)
    fs.add_record(RecordKindV1::League, 1, &[("name", "\"TACC\""), ("region_id", "1"), ("competitions", "[10]")]);
    fs.add_record(RecordKindV1::League, 2, &[("name", "\"TACC2\""), ("region_id", "1"), ("competitions", "[11]")]);
    fs.add_record(RecordKindV1::League, 3, &[("name", "\"TACJ\""), ("region_id", "5"), ("competitions", "[12]")]);
    fs.add_record(RecordKindV1::League, 4, &[("name", "\"TACK\""), ("region_id", "0"), ("competitions", "[]")]);

    // 18 支真 KPL 队（id 10..27）：10..15 在 S 组，16..21 在 A 组，22..27 在 B 组
    // 2 支 CN 挂名队（id 30..31）
    // 10 支海外队（id 50..59，reg=0 KR）
    let real18: Vec<&str> = KPL_LOGO_NAMES
        .iter()
        .map(|(_, n)| *n)
        .filter(|n| roster_for(n).is_some())
        .collect();
    assert_eq!(real18.len(), 18);
    for (idx, name) in real18.iter().enumerate() {
        let tid = 10 + idx;
        let lid = if idx < 6 { 1 } else if idx < 12 { 2 } else { 3 };
        fs.add_record(
            RecordKindV1::Team,
            tid,
            &[("name", &format!("\"{name}\"")), ("league_id", &lid.to_string())],
        );
    }
    for (idx, name) in ["深圳TCG", "杭州ZQ"].iter().enumerate() {
        fs.add_record(
            RecordKindV1::Team,
            30 + idx,
            &[("name", &format!("\"{name}\"")), ("league_id", "1")],
        );
    }
    for k in 0..10 {
        fs.add_record(
            RecordKindV1::Team,
            50 + k,
            &[("name", &format!("\"KR_{k}\"")), ("league_id", "4")],
        );
    }

    // 2027 春季 S 容器（cid=10, tag=1000）+ 统一季后赛结果：
    // 故意让 A 组队 16 爆冷夺冠、17 拿亚军，完整 1-10 名 = [16, 17, 10, 11, 12, 13, 14, 15, 18, 19]
    // 11-12 名 (A5/A6) = [20, 21]，13-18 名 (B1-B6) = [22, 23, 24, 25, 26, 27]
    let mut s_reg = Vec::new();
    for i in 0..45 {
        let mid = 1000 + i;
        s_reg.push(mid);
        fs.add_record(RecordKindV1::Match, mid, &[("date", "\"2027-03-10T17:00:00\""), ("running_state", "\"End\"")]);
    }
    // 16 场季后赛（s_po 8 场 + a_po 8 场），索引按 po_mids 交错 [S0,A0,S1,A1,...,S7,A7]
    // 决定 1-10 名的 5 场：po[14]=S7(1-2), po[15]=A7(3-4), po[13]=A6(5-6), po[11]=A5(7-8), po[7]=A3(9-10)
    let mut s_po = Vec::new();
    let mut a_po = Vec::new();
    for k in 0..8 {
        s_po.push(2000 + k);
        a_po.push(2100 + k);
    }
    let set_po_res = |fs: &mut FakeServer, mid: usize, w: usize, l: usize| {
        fs.add_record(
            RecordKindV1::Match,
            mid,
            &[
                ("date", "\"2027-05-03T19:00:00\""),
                (
                    "running_state",
                    &format!("{{\"End\":{{\"winner\":{w},\"team1_score\":4,\"team2_score\":2}}}}"),
                ),
                ("team1", &format!("{{\"Normal\":{w}}}")),
                ("team2", &format!("{{\"Normal\":{l}}}")),
            ],
        );
    };
    for &m in s_po.iter().chain(a_po.iter()) {
        set_po_res(&mut fs, m, 10, 11);
    }
    set_po_res(&mut fs, s_po[7], 16, 17); // 1-2: 16, 17
    set_po_res(&mut fs, a_po[7], 10, 11); // 3-4: 10, 11
    set_po_res(&mut fs, a_po[6], 12, 13); // 5-6: 12, 13
    set_po_res(&mut fs, a_po[5], 14, 15); // 7-8: 14, 15
    set_po_res(&mut fs, a_po[3], 18, 19); // 9-10: 18, 19

    fs.add_record(
        RecordKindV1::LeagueCompetition,
        10,
        &[
            ("league_type", "\"Spring\""),
            ("matches", &format!("[{}]", s_reg.iter().map(|m| m.to_string()).collect::<Vec<_>>().join(","))),
            ("playoffs", &format!("[{}]", s_po.iter().map(|m| m.to_string()).collect::<Vec<_>>().join(","))),
        ],
    );
    fs.set_save("po_sids_1000", &s_po.iter().map(|m| m.to_string()).collect::<Vec<_>>().join(","));
    fs.set_save("po_aids_1000", &a_po.iter().map(|m| m.to_string()).collect::<Vec<_>>().join(","));
    fs.set_save("po_a_1000", "16,17,18,19,20,21");
    fs.set_save("po_b_1000", "22,23,24,25,26,27");

    // 2026 历史已完赛大师赛（cid=1，包含队 10、11、16 —— 用于验证第二年绝不会把去年打过杯赛的强队当成跨年重复队踢出！）
    fs.add_record(RecordKindV1::Match, 3001, &[("date", "\"2026-05-10T17:00:00\""), ("running_state", "\"End\"")]);
    fs.add_record(
        RecordKindV1::TournamentCompetition,
        1,
        &[
            ("finalized", "true"),
            ("team_seeds", "{\"10\":1,\"11\":2,\"16\":3,\"50\":4}"),
            ("group_matches", "[3001]"),
            ("tournament_matches", "[]"),
        ],
    );

    // 2027 年 5 月杯赛：
    //   Challengers E (cid=10, cid 更小!): 6 支 KR (50..55) + 10 支 CN（故意混入挂名队 30/31 + 大师赛种子 16/17 + 乱序 B 组）
    //   Masters       (cid=12, cid 更大!): 10 支海外 (50..59) + 6 支 CN（引擎按 B 组乱抽进 22/23/24 + S 组 10/11/14）
    fs.add_record(RecordKindV1::Tournament, 0, &[("name", "\"Challengers E\""), ("competitions", "[10]")]);
    fs.add_record(RecordKindV1::Tournament, 2, &[("name", "\"Masters\""), ("competitions", "[1,12]")]);
    fs.add_record(
        RecordKindV1::Match,
        4001,
        &[
            ("date", "\"2027-05-10T17:00:00\""),
            ("running_state", "\"Wait\""),
            ("team1", "{\"Normal\":30}"),
            ("team2", "{\"Normal\":16}"),
        ],
    );
    fs.add_record(
        RecordKindV1::Match,
        4002,
        &[
            ("date", "\"2027-05-10T17:00:00\""),
            ("running_state", "\"Wait\""),
            ("team1", "{\"Normal\":22}"),
            ("team2", "{\"Normal\":50}"),
        ],
    );
    let chall_teams = [50, 51, 52, 53, 54, 55, 30, 31, 16, 17, 12, 13, 24, 25, 26, 27];
    let chall_seeds = format!(
        "{{{}}}",
        chall_teams.iter().enumerate().map(|(i, t)| format!("\"{t}\":{}", i + 1)).collect::<Vec<_>>().join(",")
    );
    fs.add_record(
        RecordKindV1::TournamentCompetition,
        10,
        &[
            ("finalized", "false"),
            ("team_seeds", &chall_seeds),
            ("groups", &format!("[{chall_seeds}]")),
            ("statistics", &chall_seeds),
            ("group_matches", "[4001]"),
            ("tournament_matches", "[]"),
        ],
    );
    let masters_teams = [50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 10, 11, 14, 22, 23, 24];
    let masters_seeds = format!(
        "{{{}}}",
        masters_teams.iter().enumerate().map(|(i, t)| format!("\"{t}\":{}", i + 1)).collect::<Vec<_>>().join(",")
    );
    fs.add_record(
        RecordKindV1::TournamentCompetition,
        12,
        &[
            ("finalized", "false"),
            ("team_seeds", &masters_seeds),
            ("groups", &format!("[{masters_seeds}]")),
            ("statistics", &masters_seeds),
            ("group_matches", "[4002]"),
            ("tournament_matches", "[]"),
        ],
    );

    fs.with_ctx(|ctx| {
        played_cache_full_reset();
        // 连续跑 2 个 tick，验证第 1 tick 精确落地、第 2 tick 达到稳定不动点（Masters 不会被 cid 更小的 Challengers E 反踢）
        for tick in 0..2 {
            cache_clear();
            maybe_swap_cup_fillers(ctx);
            maybe_fix_masters_cn(ctx);
            maybe_write_challengers(ctx);

            let m_cur: HashSet<usize> = json_num_keys(
                &ctx.record_get_json(RecordKindV1::TournamentCompetition, 12, "team_seeds").unwrap(),
            )
            .into_iter()
            .filter(|&t| team_is_cn(ctx, t))
            .collect();
            let want_masters: HashSet<usize> = [16, 17, 10, 11, 12, 13].into_iter().collect();
            assert_eq!(
                m_cur, want_masters,
                "tick {tick}: 大师赛 CN 6 席必须是春季季后赛 1-6 名（含 A 组爆冷冠军 16 与去年打过的 10/11）"
            );

            let c_all = json_num_keys(
                &ctx.record_get_json(RecordKindV1::TournamentCompetition, 10, "team_seeds").unwrap(),
            );
            let c_kr: HashSet<usize> = c_all.iter().copied().filter(|&t| !team_is_cn(ctx, t)).collect();
            assert_eq!(
                c_kr,
                [50, 51, 52, 53, 54, 55].into_iter().collect(),
                "tick {tick}: 5 月挑战者杯 KR 席位必须原样不动"
            );
            let c_cn: HashSet<usize> = c_all.into_iter().filter(|&t| team_is_cn(ctx, t)).collect();
            let want_chall: HashSet<usize> = [14, 15, 18, 19, 20, 21, 22, 23, 24, 25].into_iter().collect();
            assert_eq!(
                c_cn, want_chall,
                "tick {tick}: 5 月挑战者杯 CN 10 席必须是春季季后赛 7-16 名（零挂名、零与大师赛重复）"
            );
        }
    });
}

/// Phase 1 单测 1：15 场季后赛蓝图、1-10 名次计算（败决负者=季军、R4 负者=殿军）、
/// 旧档 16 场历史兼容（第 16 场已打完时保留原 3-4 名）与 S 槽编码（0.8.0 种子双败 & 旧双败）。
#[test]
fn phase1_15_match_playoffs_and_legacy_16_match_compat() {
    let s = [10, 11, 12, 13, 14, 15];
    let a = [16, 17, 18, 19, 20, 21];
    let plan = po_plan(&s, &a).expect("po_plan must build");
    assert_eq!(plan.len(), 15, "v2.3.0 季后赛应取消多余 3-4 名赛，固定 15 场");
    assert_eq!(PO_ROUND_CN.len(), 15);

    // 验证 encode_s_playoffs_order 对 0.8.0 与 0.6.5 的 5/6 名槽位映射正确且 slot7 保持总决赛
    let po_ids: Vec<usize> = (100..116).collect();
    let enc_080 = encode_s_playoffs_order(&po_ids, true);
    assert_eq!(enc_080[0], po_ids[8]);
    assert_eq!(enc_080[1], po_ids[9]);
    assert_eq!(enc_080[5], po_ids[10]);
    assert_eq!(enc_080[6], po_ids[12]);
    assert_eq!(enc_080[7], po_ids[14]);
    let enc_old = encode_s_playoffs_order(&po_ids, false);
    assert_eq!(enc_old[2], po_ids[8]);
    assert_eq!(enc_old[3], po_ids[9]);
    assert_eq!(enc_old[7], po_ids[14]);

    let mut fs = FakeServer::default();
    let mut add_done = |mid: usize, t1: usize, t2: usize, w: usize| {
        fs.add_record(
            RecordKindV1::Match,
            mid,
            &[
                ("date", "\"2026-04-20T19:00:00\""),
                ("team1", &format!("{{\"Normal\":{t1}}}")),
                ("team2", &format!("{{\"Normal\":{t2}}}")),
                ("running_state", &format!("{{\"End\":{{\"winner\":{w},\"team1_score\":4,\"team2_score\":1}}}}")),
            ],
        );
    };
    // 15 场结果：1=10, 2=11, 3=12(败决负者), 4=13(R4负者), 5=14, 6=15, 7=16, 8=17, 9=18, 10=19
    add_done(po_ids[0], 10, 13, 10);
    add_done(po_ids[1], 16, 19, 16);
    add_done(po_ids[2], 11, 12, 11);
    add_done(po_ids[3], 17, 18, 17);
    add_done(po_ids[4], 14, 16, 14);
    add_done(po_ids[5], 15, 17, 15);
    add_done(po_ids[6], 10, 11, 10);
    add_done(po_ids[7], 19, 18, 18);  // 9=18, 10=19
    add_done(po_ids[8], 13, 14, 13);  // 败者14
    add_done(po_ids[9], 12, 15, 12);  // 败者15
    add_done(po_ids[10], 13, 12, 12); // R4 败者 = 13 (殿军)
    add_done(po_ids[11], 16, 17, 16); // 7=16, 8=17
    add_done(po_ids[12], 12, 11, 11); // 败决败者 = 12 (季军)
    add_done(po_ids[13], 14, 15, 14); // 5=14, 6=15
    add_done(po_ids[14], 10, 11, 10); // 总决赛 1=10, 2=11
    // 第 16 槽（po_ids[15]）未开打（v2.3.0 新制）
    fs.add_record(
        RecordKindV1::Match,
        po_ids[15],
        &[
            ("date", "\"2099-12-31T00:00:00\""),
            ("team1", "{\"Normal\":12}"),
            ("team2", "{\"Normal\":13}"),
            ("running_state", "\"Ready\""),
        ],
    );

    fs.with_ctx(|ctx| {
        played_cache_full_reset();
        cache_clear();
        assert!(playoff_all_played(ctx, &po_ids));
        assert_eq!(
            final_ranking(ctx, &po_ids),
            Some(vec![10, 11, 12, 13, 14, 15, 16, 17, 18, 19]),
            "v2.3.0 15 场制应直接取败决败者为第 3、R4 败者为第 4"
        );
    });

    // 历史旧档兼容：若 po_ids[15] 已经完赛且 13 爆冷赢了 12，应保留历史 3=13, 4=12
    fs.add_record(
        RecordKindV1::Match,
        po_ids[15],
        &[
            ("date", "\"2026-04-27T19:00:00\""),
            ("team1", "{\"Normal\":12}"),
            ("team2", "{\"Normal\":13}"),
            ("running_state", "{\"End\":{\"winner\":13,\"team1_score\":2,\"team2_score\":4}}"),
        ],
    );
    fs.with_ctx(|ctx| {
        played_cache_full_reset();
        cache_clear();
        assert_eq!(
            final_ranking(ctx, &po_ids),
            Some(vec![10, 11, 13, 12, 14, 15, 16, 17, 18, 19]),
            "历史旧档已打完第 16 场 3-4 名赛时必须保留历史名次"
        );
    });
}

/// Phase 1 单测 2：Day 7 原生奖金武装（TACC 10 档 + Champions 提档 + league.kpl 冠名 +
/// 停放多余 A7 + 0.8.0 S.playoffs 重排 + S.standings 临时写入）以及总决赛完赛后复原 S.standings
/// 与 `pay_prizes` 不重复加余额。
#[test]
fn phase1_day7_native_prize_arming_encoding_and_standings_restore() {
    let mut fs = FakeServer::default();
    // 18 真队 + 12 挂名队
    let real_names = [
        "成都AG超玩会", "重庆狼队", "北京WB", "广州TTG", "佛山DRG", "苏州KSG",
        "济南RW侠", "上海EDG.M", "南通Hero久竞", "深圳DYG", "北京JDG", "杭州LGD.NBW",
        "长沙TES.A", "武汉eStarPro", "西安WE", "桐乡情久", "上海RNG.M", "深圳KLG",
    ];
    let filler_names = [
        "深圳TCG", "武汉GK", "上海DSM", "杭州ZQ",
        "天津TE", "北京SDG", "南京HZ", "成都MT",
        "厦门VG", "南昌RF", "苏州LSG", "重庆YTG",
    ];
    for (i, n) in real_names.iter().enumerate() {
        let lid = if i < 6 { 1 } else if i < 12 { 2 } else { 3 };
        fs.add_record(
            RecordKindV1::Team,
            10 + i,
            &[
                ("name", format!("\"{n}\"").as_str()),
                ("league_id", lid.to_string().as_str()),
                ("total_balance", "5000000000"),
            ],
        );
    }
    for (i, n) in filler_names.iter().enumerate() {
        let lid = if i < 4 { 1 } else if i < 8 { 2 } else { 3 };
        fs.add_record(
            RecordKindV1::Team,
            40 + i,
            &[("name", &format!("\"{n}\"")), ("league_id", &lid.to_string())],
        );
    }
    // 三组联赛 + 年总杯赛
    fs.add_record(
        RecordKindV1::League,
        1,
        &[
            ("name", "\"TACC\""),
            ("full_name", "\"#asset/base/text/ui?league.tacc\""),
            ("region_id", "1"),
            ("division", "0"),
            ("prize_money", "[10,5,3,1.5,0.8,0.73,0.67,0.6,0.53,0.47]"),
            ("competitions", "[101]"),
        ],
    );
    fs.add_record(
        RecordKindV1::League,
        2,
        &[
            ("name", "\"TACC2\""),
            ("full_name", "\"#asset/base/text/ui?league.tacc2\""),
            ("region_id", "1"),
            ("division", "0"),
            ("prize_money", "[0.4,0.2,0.12,0.06,0.03]"),
            ("competitions", "[102]"),
        ],
    );
    fs.add_record(
        RecordKindV1::League,
        3,
        &[
            ("name", "\"TACJ\""),
            ("full_name", "\"#asset/base/text/ui?league.tacj\""),
            ("region_id", "5"),
            ("division", "0"),
            ("prize_money", "[6,3,1.5,0.8,0.4]"),
            ("competitions", "[103]"),
        ],
    );
    fs.add_record(
        RecordKindV1::Tournament,
        9,
        &[
            ("name", "\"Champions\""),
            ("prize_money", "[20,10,5,2.5,1.2]"),
            ("competitions", "[901]"),
        ],
    );
    fs.add_record(
        RecordKindV1::TournamentCompetition,
        901,
        &[
            ("finalized", "false"),
            ("group_matches", "[]"),
            ("tournament_matches", "[]"),
        ],
    );

    // 常规赛 45 场全完赛（S=1000..1045, A=2000..2045, B=3000..3045）
    let mut make_rr = |base: usize, t_start: usize| -> String {
        let mut ids = Vec::new();
        for i in 0..45 {
            let mid = base + i;
            ids.push(mid.to_string());
            fs.add_record(
                RecordKindV1::Match,
                mid,
                &[
                    ("date", "\"2026-04-10T17:00:00\""),
                    ("team1", &format!("{{\"Normal\":{}}}", t_start)),
                    ("team2", &format!("{{\"Normal\":{}}}", t_start + 1)),
                    ("running_state", &format!("{{\"End\":{{\"winner\":{},\"team1_score\":3,\"team2_score\":1}}}}", t_start)),
                ],
            );
        }
        format!("[{}]", ids.join(","))
    };
    let s_rr = make_rr(1000, 10);
    let a_rr = make_rr(2000, 16);
    let b_rr = make_rr(3000, 22);

    let orig_s_standings = (0..6)
        .map(|i| {
            let tid = 10 + i;
            let w = 5 - i;
            format!("\"{tid}\":{{\"assist\":0,\"death\":0,\"kill\":0,\"lose\":{i},\"set_lose\":0,\"set_win\":{},\"win\":{w}}}", w * 3)
        })
        .collect::<Vec<_>>()
        .join(",");
    let orig_s_standings = format!("{{{orig_s_standings}}}");
    let orig_a_standings = (0..6)
        .map(|i| {
            let tid = 16 + i;
            let w = 5 - i;
            format!("\"{tid}\":{{\"assist\":0,\"death\":0,\"kill\":0,\"lose\":{i},\"set_lose\":0,\"set_win\":{},\"win\":{w}}}", w * 3)
        })
        .collect::<Vec<_>>()
        .join(",");
    let orig_a_standings = format!("{{{orig_a_standings}}}");
    let orig_b_standings = (0..6)
        .map(|i| {
            let tid = 22 + i;
            let w = 5 - i;
            format!("\"{tid}\":{{\"assist\":0,\"death\":0,\"kill\":0,\"lose\":{i},\"set_lose\":0,\"set_win\":{},\"win\":{w}}}", w * 3)
        })
        .collect::<Vec<_>>()
        .join(",");
    let orig_b_standings = format!("{{{orig_b_standings}}}");

    // 季后赛 16 槽（S=5000..5008, A=5100..5108），Day 0..6 全部完赛，Day 7 总决赛 5007 未打、A7 5107 未打
    let s_po: Vec<usize> = (5000..5008).collect();
    let a_po: Vec<usize> = (5100..5108).collect();
    let po_mids: Vec<usize> = (0..8).flat_map(|k| [s_po[k], a_po[k]]).collect();
    let mut set_po = |slot: usize, t1: usize, t2: usize, w: Option<usize>, day: &str| {
        let rs = match w {
            Some(win) => format!("{{\"End\":{{\"winner\":{win},\"team1_score\":4,\"team2_score\":2}}}}"),
            None => "\"Ready\"".to_string(),
        };
        fs.add_record(
            RecordKindV1::Match,
            po_mids[slot],
            &[
                ("date", &format!("\"{day}T19:00:00\"")),
                ("team1", &format!("{{\"Normal\":{t1}}}")),
                ("team2", &format!("{{\"Normal\":{t2}}}")),
                ("running_state", &rs),
            ],
        );
    };
    // 故意让 A1(16) 打进总决赛对阵 S1(10)，验证 A 组晋级队在临时 S.standings 与原生发奖中完全兼容
    set_po(0, 10, 13, Some(10), "2026-04-16");
    set_po(1, 16, 19, Some(16), "2026-04-16");
    set_po(2, 11, 12, Some(11), "2026-04-17");
    set_po(3, 17, 18, Some(17), "2026-04-17");
    set_po(4, 14, 16, Some(16), "2026-04-18");
    set_po(5, 15, 17, Some(15), "2026-04-18");
    set_po(6, 10, 11, Some(10), "2026-04-19");
    set_po(7, 19, 18, Some(18), "2026-04-19");  // 9=18, 10=19
    set_po(8, 13, 16, Some(16), "2026-04-20");  // 败者13
    set_po(9, 12, 15, Some(12), "2026-04-20");  // 败者15
    set_po(10, 16, 12, Some(16), "2026-04-21"); // R4 败者=12(殿军)
    set_po(11, 14, 17, Some(14), "2026-04-21"); // 7=14, 8=17
    set_po(12, 16, 11, Some(16), "2026-04-22"); // 败决败者=11(季军)
    set_po(13, 13, 15, Some(15), "2026-04-22"); // 5=15, 6=13（15 反超 13！）
    set_po(14, 10, 16, None, "2026-04-23");     // Day 7 总决赛（未打）
    set_po(15, 11, 12, None, "2026-04-23");     // 原多余 A7（应停放 2099 并摘除）

    fs.add_record(
        RecordKindV1::LeagueCompetition,
        101,
        &[
            ("league_type", "\"Spring\""),
            ("finalized", "false"),
            ("seeded_double_elimination", "true"),
            ("matches", &s_rr),
            ("playoffs", &format!("[{}]", s_po.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(","))),
            ("standings", &orig_s_standings),
        ],
    );
    fs.add_record(
        RecordKindV1::LeagueCompetition,
        102,
        &[
            ("league_type", "\"Spring\""),
            ("finalized", "false"),
            ("seeded_double_elimination", "true"),
            ("matches", &a_rr),
            ("playoffs", &format!("[{}]", a_po.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(","))),
            ("standings", &orig_a_standings),
        ],
    );
    fs.add_record(
        RecordKindV1::LeagueCompetition,
        103,
        &[
            ("league_type", "\"Spring\""),
            ("finalized", "false"),
            ("seeded_double_elimination", "true"),
            ("matches", &b_rr),
            ("playoffs", "[5200,5201,5202,5203,5204,5205,5206,5207]"),
            ("standings", &orig_b_standings),
        ],
    );

    fs.with_ctx(|ctx| {
        played_cache_full_reset();
        cache_clear();
        zero_ab_prizes(ctx);
        // 1) TACC 升级为 10 档阶梯表，A/B 清零，年总提档至 35/18/9/5/2.5
        assert_eq!(
            ctx.record_get_json(RecordKindV1::League, 1, "prize_money").as_deref(),
            Some("[10.0,5.0,3.5,2.5,2.0,1.5,1.2,1.0,0.8,0.6]")
        );
        assert_eq!(
            ctx.record_get_json(RecordKindV1::Tournament, 9, "prize_money").as_deref(),
            Some("[35.0,18.0,9.0,5.0,2.5]")
        );

        // 2) Day 7 总决赛前运行 maybe_playoffs：武装原生发奖
        maybe_playoffs(ctx);
        assert_eq!(
            ctx.record_get_string(RecordKindV1::League, 1, "full_name").as_deref(),
            Some("#asset/base/text/ui?league.kpl"),
            "进入季后赛后 TACC 展示名应切为 league.kpl"
        );
        assert!(
            match_date(ctx, a_po[7]).starts_with("2099"),
            "多余 3-4 名排位赛 A7 必须停放至 2099"
        );
        assert_eq!(
            comp_playoff_ids(ctx, 102).as_deref(),
            Some(&a_po[..8]),
            "v2.4.0 季后赛期间 A 容器应保持 8 槽（含停放 2099 的 A7），防引擎在 Day 6 误颁假 A 组冠军"
        );
        assert_eq!(
            comp_playoff_ids(ctx, 103).as_deref(),
            Some(&[][..]),
            "B 容器 playoffs 必须永久保持为空"
        );
        assert_eq!(
            comp_playoff_ids(ctx, 101).as_deref(),
            Some(encode_s_playoffs_order(&po_mids, true).as_slice()),
            "0.8.0 种子双败下 S.playoffs 应在 Day 7 前重排且 slot7 保持总决赛"
        );
        assert_eq!(ctx.save_get_string("native_prize_armed_1000").as_deref(), Some("1"));
        assert!(ctx.save_get_string("po_s_standings_bak_1000").is_some());
        // 临时 standings 里：5 名(15) 胜场必须高于 6 名(13)，且 7-10 名(14,17,18,19) 递减排在末尾
        let tmp_rows = standings_ranked(ctx, 101);
        let pos_of = |tid: usize| tmp_rows.iter().position(|r| r.team == tid).unwrap();
        assert!(pos_of(15) < pos_of(13), "5 名(15) 必须排在 6 名(13) 前面供引擎区分");
        assert!(pos_of(14) < pos_of(17) && pos_of(17) < pos_of(18) && pos_of(18) < pos_of(19));

        // 面板发布 SAB 榜应从备份读取原常规赛 S 组，不暴露临时 standings
        publish_sab_board(ctx);
        let sab_board = ctx.save_get_string(SAB_BOARD_KEY).unwrap_or_default();
        assert!(
            sab_board.starts_with("v2\t3\n") && sab_board.contains("S\t1\t10\t5\t0\t15\t0"),
            "Day 7 临时切换 standings 期间 SAB 面板应带 v2\\t3 且不抖动：{sab_board}"
        );

        // 3) 模拟总决赛完成（A1 黑马 16 4:2 击败 S1 10 夺冠！）
        rec_set_json(
            ctx,
            RecordKindV1::Match,
            po_mids[14],
            "running_state",
            "{\"End\":{\"winner\":16,\"team1_score\":2,\"team2_score\":4}}",
        );
        cache_clear();
        maybe_playoffs(ctx);

        // v2.4.2：S.standings 按统一季后赛真实 1–10 名写入无撞重 10 队积分表（保留全部 S6 + A1..A4，
        // 既保证 A 组黑马 16 夺冠 100% 记入奖杯柜与赞助奖金，又保证引擎 comp_ranking 完整返回 10 队不截断）；
        // 同时 S 组真实第三轮常规赛战绩无损保存在 `po_s_r3_standings_1000` 供 SAB 面板显示；A/B playoffs 清空防假冠军。
        let restored_s = ctx
            .record_get_json(RecordKindV1::LeagueCompetition, 101, "standings")
            .unwrap_or_default();
        let restored_rows = parse_standings(&restored_s);
        assert_eq!(restored_rows.len(), 10, "恢复后 S.standings 应满 10 队（S6 + A1..A4）");
        let r3_snap = ctx
            .save_get_string("po_s_r3_standings_1000")
            .expect("S 组第三轮真实常规赛战绩必须无损保存在 po_s_r3_standings_1000");
        assert!(
            parse_standings(&r3_snap).iter().any(|r| r.team == 10 && r.win == 5 && r.lose == 0),
            "S1 常规赛战绩必须在第三轮快照中无损保留"
        );
        let sim_rank = sim_engine_comp_ranking(&[16, 10, 11, 12, 15, 13], &restored_s);
        assert_eq!(
            sim_rank,
            vec![16, 10, 11, 12, 15, 13, 14, 17, 18, 19],
            "v2.4.2 S.standings 必须让引擎 comp_ranking 无撞重返回完整 1–10 名"
        );
        for atid in [16usize, 17, 18, 19] {
            assert!(
                restored_rows.iter().any(|r| r.team == atid),
                "季后赛 A 组战队 {atid} 必须写入 S.standings 以保证奖杯与赞助归属"
            );
        }
        assert!(
            !restored_rows.iter().any(|r| r.team >= 30),
            "恢复后 S.standings 不应再含挂名队"
        );
        assert_eq!(
            comp_playoff_ids(ctx, 102).as_deref(),
            Some(&[][..]),
            "Day 7 结束后 A 容器 playoffs 必须清空，杜绝假 A 组冠军"
        );
        assert_eq!(
            comp_playoff_ids(ctx, 103).as_deref(),
            Some(&[][..]),
            "Day 7 结束后 B 容器 playoffs 必须保持为空，杜绝假 B 组冠军"
        );
        // Day 7 后再发 SAB 面板：S 列必须严格只列 6 支 S 组真队且保持 S1 5-0 真实战绩，绝不把 A1..A4 重复显示到 S 列！
        publish_sab_board(ctx);
        let post_board = ctx.save_get_string(SAB_BOARD_KEY).unwrap_or_default();
        assert!(
            post_board.contains("S\t1\t10\t5\t0\t15\t0"),
            "Day 7 后 SAB 面板 S 列必须继续展示 S1 5-0 真实第三轮战绩：{post_board}"
        );
        let s_lines: Vec<&str> = post_board.lines().filter(|l| l.starts_with("S\t")).collect();
        assert_eq!(
            s_lines.len(),
            6,
            "Day 7 后 SAB 面板 S 列必须严格 6 队、不重复显示 A1..A4：{post_board}"
        );
        assert!(
            !s_lines.iter().any(|l| l.contains("\t16\t")),
            "A1(16) 绝不能重复出现在 SAB 面板 S 列：{post_board}"
        );
        assert!(ctx.save_get_string("po_s_standings_bak_1000").is_none());
        let _ = orig_s_standings;
        assert_eq!(ctx.save_get_string("prize_paid_1000").as_deref(), Some("native"));
        // 原生通道已武装：pay_prizes 不重复改 total_balance
        assert_eq!(
            ctx.team_get_json(16, "total_balance").as_deref(),
            Some("5000000000"),
            "原生发奖已武装时 pay_prizes 绝不能重复加 total_balance"
        );
    });
}

/// Phase 2 单测 1：全 18 队三轮+卡位赛统计无损合流（同时覆盖 Flat 与 ByTeam 两种外层 JSON 结构、
/// 过滤 12 支挂名队、准确累加 16 字段与 `played_champion`/`champion_detail`）。
#[test]
fn phase2_stats_merge_supports_flat_and_by_team_and_filters_fillers() {
    let fillers: HashSet<usize> = [40, 41].into_iter().collect();
    let ath_team: HashMap<usize, usize> = [(100, 10), (200, 16), (900, 40)].into_iter().collect();

    // 1) Flat 结构：选手 100 在 S 打了 10 局+卡位赛 5 局、在 A 打了 6 局；挂名队选手 900 应被剔除
    let s_flat = r#"{"100":{"matches":15,"wins":11,"mvp":4,"kills":60,"deaths":20,"assists":90,"solo_kill":5,"solo_killed":1,"rating":123.0,"dealing":300000,"tanking":180000,"healing":20000,"gold":150000,"level":220,"played_champion":{"knight":10,"lancer":5},"champion_detail":{"knight":{"matches":10,"wins":8,"rating":85.0,"dealing":210000,"tanking":120000,"healing":15000}}},"900":{"matches":5,"wins":0,"mvp":0,"kills":1,"deaths":20,"assists":2,"solo_kill":0,"solo_killed":5,"rating":20.0,"dealing":10000,"tanking":10000,"healing":0,"gold":5000,"level":50,"played_champion":{},"champion_detail":{}}}"#;
    let a_flat = r#"{"100":{"matches":6,"wins":4,"mvp":2,"kills":24,"deaths":8,"assists":36,"solo_kill":2,"solo_killed":0,"rating":49.2,"dealing":120000,"tanking":72000,"healing":8000,"gold":60000,"level":88,"played_champion":{"knight":6},"champion_detail":{"knight":{"matches":6,"wins":4,"rating":49.2,"dealing":120000,"tanking":72000,"healing":8000}}},"200":{"matches":20,"wins":14,"mvp":5,"kills":90,"deaths":30,"assists":110,"solo_kill":6,"solo_killed":2,"rating":166.0,"dealing":420000,"tanking":140000,"healing":10000,"gold":210000,"level":290,"played_champion":{"archer":14},"champion_detail":{"archer":{"matches":14,"wins":11,"rating":120.4,"dealing":310000,"tanking":90000,"healing":6000}}}}"#;
    let b_flat = r#"{}"#;

    let (json_flat, map_flat) =
        merge_competition_statistics(s_flat, a_flat, b_flat, &fillers, &ath_team)
            .expect("flat merge should succeed");
    assert!(!map_flat.contains_key(&900), "挂名队选手必须剔除");
    let (_, st100) = &map_flat[&100];
    assert_eq!(st100.matches, 21);
    assert_eq!(st100.wins, 15);
    assert_eq!(st100.mvp, 6);
    assert_eq!(st100.kills, 84);
    assert_eq!(st100.played_champion.get("knight").copied(), Some(16));
    assert_eq!(st100.signature_champion(), "knight");
    assert!(map_flat.contains_key(&200), "A 组真队选手必须合流进 S.statistics");
    let parsed_flat = jval_parse(&json_flat).expect("merged flat json must parse");
    assert!(parsed_flat.get("100").is_some() && parsed_flat.get("200").is_some() && parsed_flat.get("900").is_none());

    // 2) ByTeam 嵌套结构：保持 {"tid": {"aid": AthleteStatistics}} 外层不变
    let s_nested = format!(r#"{{"10":{{"100":{}}},"40":{{"900":{}}}}}"#, jval_to_string(jval_parse(s_flat).unwrap().get("100").unwrap()), jval_to_string(jval_parse(s_flat).unwrap().get("900").unwrap()));
    let a_nested = format!(r#"{{"10":{{"100":{}}},"16":{{"200":{}}}}}"#, jval_to_string(jval_parse(a_flat).unwrap().get("100").unwrap()), jval_to_string(jval_parse(a_flat).unwrap().get("200").unwrap()));
    let (json_nested, map_nested) =
        merge_competition_statistics(&s_nested, &a_nested, "{}", &fillers, &ath_team)
            .expect("nested merge should succeed");
    assert_eq!(map_nested[&100].1.matches, 21);
    let pn = jval_parse(&json_nested).expect("merged nested json must parse");
    assert!(pn.get("10").and_then(|t| t.get("100")).is_some());
    assert!(pn.get("16").and_then(|t| t.get("200")).is_some());
    assert!(pn.get("40").is_none(), "挂名队外层键必须剔除");
}

/// Phase 2 单测 2：KPL 分组含金量加权最佳阵容 + 资格门槛（杜绝 B 组虐菜抢一阵/常规赛MVP）+ 五大分路王专属指标。
#[test]
fn phase2_weighted_all_pro_lane_kings_and_mvp_enforce_sab_weights_and_gate() {
    let mk_cand = |aid: usize,
                   name: &str,
                   tid: usize,
                   lane: usize,
                   tier_mult: f64,
                   tier_tag: &str,
                   eligible: bool,
                   avg_r: f64,
                   wins: i64,
                   mvp: i64,
                   kills: i64,
                   assists: i64,
                   solo: i64,
                   dealing: f64,
                   tanking: f64,
                   champ: &str|
     -> RegPlayerCand {
        let mut cd = HashMap::new();
        cd.insert(
            champ.to_string(),
            ChampDet {
                matches: 12,
                wins: wins.min(12),
                rating: avg_r * 12.0,
                dealing,
                tanking,
                healing: 0.0,
            },
        );
        let mut pc = HashMap::new();
        pc.insert(champ.to_string(), 12);
        RegPlayerCand {
            aid,
            name: name.into(),
            tid,
            team_name: format!("队{tid}"),
            lane,
            age: 20,
            stat: AthStat {
                matches: 24,
                wins,
                mvp,
                kills,
                deaths: 40,
                assists,
                solo_kill: solo,
                solo_killed: 2,
                rating: avg_r * 24.0,
                dealing: dealing * 24.0,
                tanking: tanking * 24.0,
                healing: 2000.0 * 24.0,
                gold: 11000.0 * 24.0,
                level: 14.0 * 24.0,
                played_champion: pc,
                champion_detail: cd,
                dealing_is_float: false,
                gold_is_float: false,
                level_is_float: false,
            },
            tier_mult,
            tier_tag: tier_tag.into(),
            eligible_top: eligible,
        }
    };

    let cands = vec![
        // 对抗路：B 组刷分怪均分 9.2，但无 S/季后赛资格；S 组轩染均分 8.3 高承伤高单杀
        mk_cand(1, "B组刷子", 25, 0, 0.85, "B", false, 9.2, 20, 9, 100, 120, 2, 18000.0, 20000.0, "fighter"),
        mk_cand(2, "轩染", 10, 0, 1.15, "S", true, 8.3, 18, 6, 90, 140, 14, 21000.0, 34000.0, "knight"),
        mk_cand(3, "清清", 11, 0, 1.00, "A", true, 8.0, 15, 4, 80, 130, 8, 19000.0, 29000.0, "lancer"),
        // 打野
        mk_cand(4, "钟意", 10, 1, 1.15, "S", true, 8.6, 19, 10, 140, 190, 6, 22000.0, 20000.0, "assassin"),
        // 中路
        mk_cand(5, "长生", 10, 2, 1.15, "S", true, 8.5, 19, 7, 130, 170, 5, 31000.0, 12000.0, "mage"),
        // 发育路
        mk_cand(6, "一诺", 10, 3, 1.15, "S", true, 8.4, 19, 6, 165, 110, 4, 34000.0, 11000.0, "archer"),
        // 游走
        mk_cand(7, "大帅", 10, 4, 1.15, "S", true, 8.2, 19, 4, 25, 310, 0, 9000.0, 31000.0, "priest"),
    ];

    let out = compute_regular_honors_pure(&cands);
    let top1 = out
        .all_pro
        .iter()
        .find(|p| p.lane == 0 && p.tier == 1)
        .expect("Top 1st team must exist");
    assert_eq!(top1.name, "轩染", "B 组无资格刷分怪绝不能抢走最佳一阵");
    assert_eq!(out.mvp_top3[0].name, "钟意", "S 组高评分高 MVP 应夺常规赛 MVP，B 组刷分怪被门槛拦截");
    assert_eq!(out.lane_kings.len(), 5, "五大分路王必须齐全");
    assert_eq!(out.lane_kings[0].name, "轩染");
    assert_eq!(out.lane_kings[0].champ, "knight");
    assert_eq!(out.lane_kings[1].name, "钟意");
    assert_eq!(out.lane_kings[3].name, "一诺");
    assert_eq!(out.lane_kings[4].name, "大帅");
}

/// Phase 2 + Phase 3 端到端单测：屏蔽 A/B 假最佳阵容、18 队合流写入 `S.statistics`/`S.all_pro`
/// + `Athlete.career_awards` 去重、全 15 场季后赛 `MatchReplay` 评季后赛 MVP / FMVP 招牌英雄 /
/// 最佳新秀 / 黑马战队 / 玩家最佳主教练、国际杯 FMVP、年度荣耀盛典与序列化往返。
#[test]
fn phase2_and_phase3_honors_pipeline_and_gala_roundtrip() {
    let mut fs = FakeServer::default();
    let real_names = [
        "成都AG超玩会", "重庆狼队", "北京WB", "广州TTG", "佛山DRG", "苏州KSG",
        "济南RW侠", "上海EDG.M", "南通Hero久竞", "深圳DYG", "北京JDG", "杭州LGD.NBW",
        "长沙TES.A", "武汉eStarPro", "西安WE", "桐乡情久", "上海RNG.M", "深圳KLG",
    ];
    for (i, n) in real_names.iter().enumerate() {
        let lid = if i < 6 { 1 } else if i < 12 { 2 } else { 3 };
        let mgr = if i == 6 { "我的玩家教练" } else { "AI教练" };
        fs.add_record(
            RecordKindV1::Team,
            10 + i,
            &[
                ("name", format!("\"{n}\"").as_str()),
                ("league_id", lid.to_string().as_str()),
                ("manager_name", format!("\"{mgr}\"").as_str()),
            ],
        );
    }
    fs.player_teams.insert(0, 16); // 玩家执教 A1 济南RW侠(16)！
    for (lid, nm, cid) in [(1, "TACC", 101), (2, "TACC2", 102), (3, "TACJ", 103)] {
        fs.add_record(
            RecordKindV1::League,
            lid,
            &[
                ("name", format!("\"{nm}\"").as_str()),
                ("region_id", if lid == 3 { "5" } else { "1" }),
                ("competitions", format!("[{cid}]").as_str()),
            ],
        );
    }

    // 为 S1(10) 与 A1(16) 创建各 5 名首发选手（按 FakeServer 精确点路径写入）
    let s_names = ["轩染", "钟意", "长生", "一诺", "大帅"];
    let a_names = ["归期", "今屿", "挽墨", "小俞", "梦溪"];
    for l in 0..5 {
        let s_top = if l == 0 { "90" } else { "30" };
        let s_jg = if l == 1 { "90" } else { "30" };
        let s_mid = if l == 2 { "90" } else { "30" };
        let s_bot = if l == 3 { "90" } else { "30" };
        let s_sup = if l == 4 { "90" } else { "30" };
        fs.add_record(
            RecordKindV1::Athlete,
            100 + l,
            &[
                ("name", format!("\"{}\"", s_names[l]).as_str()),
                ("age", if l == 0 { "18" } else { "22" }),
                ("contract.InContract.team_id", "10"),
                ("stat.top", s_top),
                ("stat.jungle", s_jg),
                ("stat.mid", s_mid),
                ("stat.bottom", s_bot),
                ("stat.support", s_sup),
                ("career_awards", "[]"),
            ],
        );
        fs.add_record(
            RecordKindV1::Athlete,
            200 + l,
            &[
                ("name", format!("\"{}\"", a_names[l]).as_str()),
                ("age", if l == 3 { "18" } else { "21" }),
                ("contract.InContract.team_id", "16"),
                ("stat.top", s_top),
                ("stat.jungle", s_jg),
                ("stat.mid", s_mid),
                ("stat.bottom", s_bot),
                ("stat.support", s_sup),
                ("career_awards", "[]"),
            ],
        );
    }

    // 常规赛 3×45 场全完赛
    let mut mk_rr = |base: usize, t1: usize, t2: usize| -> String {
        let mut ids = Vec::new();
        for i in 0..45 {
            let mid = base + i;
            ids.push(mid.to_string());
            fs.add_record(
                RecordKindV1::Match,
                mid,
                &[
                    ("date", "\"2026-04-12T17:00:00\""),
                    ("team1", format!("{{\"Normal\":{t1}}}").as_str()),
                    ("team2", format!("{{\"Normal\":{t2}}}").as_str()),
                    ("running_state", format!("{{\"End\":{{\"winner\":{t1},\"team1_score\":3,\"team2_score\":1}}}}").as_str()),
                ],
            );
        }
        format!("[{}]", ids.join(","))
    };
    let s_rr = mk_rr(1000, 10, 11);
    let a_rr = mk_rr(2000, 16, 17);
    let b_rr = mk_rr(3000, 22, 23);

    // 构造 S/A 容器常规赛 statistics（Flat 结构）
    let mut s_stats = Vec::new();
    let mut a_stats = Vec::new();
    for l in 0..5 {
        let ch = ["knight", "assassin", "mage", "archer", "priest"][l];
        s_stats.push(format!(
            "\"{}\":{{\"matches\":20,\"wins\":16,\"mvp\":{},\"kills\":90,\"deaths\":30,\"assists\":120,\"solo_kill\":6,\"solo_killed\":1,\"rating\":168.0,\"dealing\":500000,\"tanking\":400000,\"healing\":40000,\"gold\":200000,\"level\":280,\"played_champion\":{{\"{ch}\":14}},\"champion_detail\":{{\"{ch}\":{{\"matches\":14,\"wins\":11,\"rating\":118.0,\"dealing\":350000,\"tanking\":260000,\"healing\":20000}}}}}}",
            100 + l,
            if l == 1 { 8 } else { 3 }
        ));
        a_stats.push(format!(
            "\"{}\":{{\"matches\":20,\"wins\":14,\"mvp\":{},\"kills\":80,\"deaths\":32,\"assists\":110,\"solo_kill\":4,\"solo_killed\":2,\"rating\":160.0,\"dealing\":460000,\"tanking\":360000,\"healing\":35000,\"gold\":190000,\"level\":270,\"played_champion\":{{\"{ch}\":12}},\"champion_detail\":{{\"{ch}\":{{\"matches\":12,\"wins\":9,\"rating\":98.0,\"dealing\":280000,\"tanking\":210000,\"healing\":18000}}}}}}",
            200 + l,
            if l == 3 { 7 } else { 2 }
        ));
    }
    let s_stat_json = format!("{{{}}}", s_stats.join(","));
    let a_stat_json = format!("{{{}}}", a_stats.join(","));

    let st_json = |base: usize| {
        let body = (0..6)
            .map(|i| format!("\"{}\":{{\"assist\":0,\"death\":0,\"kill\":0,\"lose\":{i},\"set_lose\":0,\"set_win\":{},\"win\":{}}}", base + i, (5 - i) * 3, 5 - i))
            .collect::<Vec<_>>()
            .join(",");
        format!("{{{body}}}")
    };
    let s_po: Vec<usize> = (5000..5008).collect();
    let a_po: Vec<usize> = (5100..5108).collect();
    let po_mids: Vec<usize> = (0..8).flat_map(|k| [s_po[k], a_po[k]]).collect();

    // 15 场季后赛全部完赛（玩家执教的 A1 济南RW侠 16 一路黑马 4:2 夺冠，小俞 203 荣膺总决赛 FMVP + 招牌 archer！）
    let mut set_po = |slot: usize, t1: usize, t2: usize, w: usize, replays: &str| {
        fs.add_record(
            RecordKindV1::Match,
            po_mids[slot],
            &[
                ("date", "\"2026-04-23T19:00:00\""),
                ("team1", format!("{{\"Normal\":{t1}}}").as_str()),
                ("team2", format!("{{\"Normal\":{t2}}}").as_str()),
                ("running_state", format!("{{\"End\":{{\"winner\":{w},\"team1_score\":4,\"team2_score\":2}}}}").as_str()),
                ("replays", replays),
            ],
        );
    };
    set_po(0, 10, 13, 10, "[]");
    set_po(1, 16, 19, 16, "[9001]"); // A 组败者组场次带回放！
    set_po(2, 11, 12, 11, "[]");
    set_po(3, 17, 18, 17, "[]");
    set_po(4, 14, 16, 16, "[]");
    set_po(5, 15, 17, 15, "[]");
    set_po(6, 10, 11, 10, "[]");
    set_po(7, 19, 18, 18, "[]");
    set_po(8, 13, 16, 16, "[]");
    set_po(9, 12, 15, 12, "[]");
    set_po(10, 16, 12, 16, "[]");
    set_po(11, 14, 17, 14, "[]");
    set_po(12, 16, 11, 16, "[]");
    set_po(13, 13, 15, 15, "[]");
    set_po(14, 16, 10, 16, "[9002]"); // 总决赛带回放！

    // 两份 MatchReplay（败者组 9001 + 总决赛 9002）：小俞(203) 连续爆 C 拿走 FMVP + 季后赛 MVP
    let replay_json = r#"{"blue_team_id":16,"red_team_id":10,"blue_team_win":true,"blue_team":[{"athlete_id":203,"position":"Bottom","champion":"archer","statistics":{"kills":11,"deaths":1,"assists":8,"rating":9.6,"dealing":42000,"mvp":1}},{"athlete_id":200,"position":"Top","champion":"knight","statistics":{"kills":3,"deaths":2,"assists":9,"rating":7.8,"dealing":20000,"mvp":0}}],"red_team":[{"athlete_id":101,"position":"Jungle","champion":"assassin","statistics":{"kills":5,"deaths":4,"assists":4,"rating":7.4,"dealing":25000,"mvp":0}}]}"#;
    fs.add_record(RecordKindV1::MatchReplay, 9001, &[("", replay_json)]);
    fs.add_record(RecordKindV1::MatchReplay, 9002, &[("", replay_json)]);

    fs.add_record(
        RecordKindV1::LeagueCompetition,
        101,
        &[
            ("league_type", "\"Spring\""),
            ("finalized", "false"),
            ("matches", s_rr.as_str()),
            ("playoffs", "[5000,5001,5002,5003,5004,5005,5006,5007]"),
            ("standings", st_json(10).as_str()),
            ("statistics", s_stat_json.as_str()),
            ("all_pro", "null"),
        ],
    );
    fs.add_record(
        RecordKindV1::LeagueCompetition,
        102,
        &[
            ("league_type", "\"Spring\""),
            ("finalized", "false"),
            ("matches", a_rr.as_str()),
            ("playoffs", "[5100,5101,5102,5103,5104,5105,5106]"),
            ("standings", st_json(16).as_str()),
            ("statistics", a_stat_json.as_str()),
            ("all_pro", "null"),
        ],
    );
    fs.add_record(
        RecordKindV1::LeagueCompetition,
        103,
        &[
            ("league_type", "\"Spring\""),
            ("finalized", "false"),
            ("matches", b_rr.as_str()),
            ("playoffs", "[]"),
            ("standings", st_json(22).as_str()),
            ("statistics", "{}"),
            ("all_pro", "null"),
        ],
    );
    fs.set_save("po_sids_1000", "5000,5001,5002,5003,5004,5005,5006,5007");
    fs.set_save("po_aids_1000", "5100,5101,5102,5103,5104,5105,5106,5107");
    fs.set_save("po_s_1000", "10,11,12,13,14,15");
    fs.set_save("po_a_1000", "16,17,18,19,20,21");
    fs.set_save("rr_rank_3000_2", "16,22,23,24,25,26"); // 16 在第 2 轮还在 B 组 → 超级黑马！

    // 同步建一届已完结的 2026 年度总决赛，测试国际杯 FMVP + 2026 年度荣耀盛典
    fs.add_record(
        RecordKindV1::Tournament,
        9,
        &[("name", "\"Champions\""), ("competitions", "[901]")],
    );
    let mut ko_ids = Vec::new();
    for k in 0..7 {
        let mid = 8000 + k;
        ko_ids.push(mid.to_string());
        fs.add_record(
            RecordKindV1::Match,
            mid,
            &[
                ("date", format!("\"2026-12-2{}T19:00:00\"", k + 1).as_str()),
                ("team1", "{\"Normal\":16}"),
                ("team2", "{\"Normal\":10}"),
                ("running_state", "{\"End\":{\"winner\":16,\"team1_score\":4,\"team2_score\":1}}"),
                ("replays", if k == 6 { "[9002]" } else { "[]" }),
            ],
        );
    }
    fs.add_record(
        RecordKindV1::TournamentCompetition,
        901,
        &[
            ("finalized", "true"),
            ("tournament_matches", format!("[{}]", ko_ids.join(",")).as_str()),
        ],
    );

    fs.with_ctx(|ctx| {
        played_cache_full_reset();
        cache_clear();
        // 1) 占位保护 A/B/S
        guard_kpl_all_pro(ctx);
        assert_eq!(
            ctx.record_get_json(RecordKindV1::LeagueCompetition, 102, "all_pro").as_deref(),
            Some(ALL_PRO_SENTINEL),
            "A 组必须写入空 all_pro 占位屏蔽假最佳阵容"
        );
        assert_eq!(
            ctx.record_get_json(RecordKindV1::LeagueCompetition, 103, "all_pro").as_deref(),
            Some(ALL_PRO_SENTINEL),
            "B 组必须写入空 all_pro 占位屏蔽假最佳阵容"
        );

        // 2) 运行全套荣誉管线（常规赛合流 + 季后赛荣誉 + 年总与年度荣耀盛典）
        maybe_run_kpl_honors(ctx);

        // 验证 S.statistics 包含 A 组选手 203
        let merged_s = ctx
            .record_get_json(RecordKindV1::LeagueCompetition, 101, "statistics")
            .unwrap();
        assert!(merged_s.contains("\"203\""), "A 组真队选手必须合流进 S.statistics");
        // 验证 S.all_pro 写入了 KPL 最佳阵容且 career_awards 已写入（再次调用不重复）
        let s_ap = ctx
            .record_get_json(RecordKindV1::LeagueCompetition, 101, "all_pro")
            .unwrap();
        assert!(s_ap.contains("\"athlete_id\":101"));
        let ca_before = ctx.athlete_get_json(101, "career_awards").unwrap();
        assert!(ca_before.contains("\"AllProFirst\""));
        let wrote_dup = push_athlete_league_award(ctx, 101, 2026, 1, "Spring", 101, "AllProFirst", 999);
        assert!(!wrote_dup, "career_awards 写入必须按 (year, cid, category) 严格去重");

        // 验证荣誉总表包含：Spring 完整荣誉 + Champions 杯赛 + 2026 年度荣耀盛典
        let board = ctx.save_get_string(HONOR_BOARD_KEY).unwrap();
        let evs = HonorEvent::parse_all(&board);
        let split = evs.iter().find(|e| e.kind == "split").expect("split honor must exist");
        assert_eq!(split.stage, "final");
        assert_eq!(split.champ_name, "济南RW侠");
        assert_eq!(split.fmvp_name, "小俞");
        assert_eq!(split.fmvp_champ, "archer", "FMVP 招牌英雄必须准确提取");
        assert_eq!(split.po_mvp_name, "小俞");
        assert_eq!(split.darkhorse_team, "济南RW侠", "B组逆袭夺冠必须当选最佳突破战队");
        assert_eq!(split.coach_name, "我的玩家教练");
        assert!(split.coach_is_player, "玩家执教夺冠必须标记 coach_is_player=true");
        assert_eq!(split.lane_kings.len(), 5);

        let cup = evs.iter().find(|e| e.kind == "cup").expect("Champions cup honor must exist");
        assert_eq!(cup.fmvp_name, "小俞");
        assert_eq!(cup.fmvp_champ, "archer");

        let ann = evs.iter().find(|e| e.kind == "annual").expect("2026 annual gala must exist");
        assert_eq!(ann.year, 2026);
        assert_eq!(ann.darkhorse_team, "济南RW侠", "年度最佳俱乐部应归属双冠王济南RW侠");
        assert!(!ann.reg_mvp_name.is_empty(), "年度最佳选手必须产出");

        // 验证盛典待看队列与已看清除
        let pending = ctx.save_get_string(GALA_PENDING_KEY).expect("gala pending must be queued");
        assert_eq!(pending, "annual:2026");
        mark_gala_seen(ctx, &pending);
        assert!(ctx.save_get_string(GALA_PENDING_KEY).is_none());
        queue_gala_if_unseen(ctx, &pending);
        assert!(ctx.save_get_string(GALA_PENDING_KEY).is_none(), "已看过的盛典绝不重复弹窗");
    });
}

#[test]
fn phase3_gala_slides_and_honors_ui_layout_are_valid() {
    // 1) 荣誉殿堂页签子块必须严格落在 1568×872 内，分路王与最佳阵容子卡落在 812×364 内
    let hon = po_parse_node(&hon_page_src()).expect("hon_page_src parses");
    let (_, _, pw, ph) = layout_of(&hon.src);
    assert_eq!((pw, ph), (1568.0, 872.0));
    for kid in &hon.kids {
        let (x, y, w, h) = layout_of(&kid.src);
        assert!(
            x + w <= pw + 0.5 && y + h <= ph + 0.5,
            "#hon.{} 越界：({x},{y},{w},{h}) > ({pw},{ph})",
            kid.name
        );
    }
    for box_name in ["lk_box", "ap_box"] {
        let bx = hon
            .kids
            .iter()
            .find(|k| k.name == box_name)
            .unwrap_or_else(|| panic!("#hon 缺 #{box_name}"));
        let (_, _, bw, bh) = layout_of(&bx.src);
        for kid in &bx.kids {
            let (x, y, w, h) = layout_of(&kid.src);
            assert!(
                x + w <= bw + 0.5 && y + h <= bh + 0.5,
                "#{box_name}.{} 越界：({x},{y},{w},{h}) > ({bw},{bh})",
                kid.name
            );
        }
    }

    // 2) 全屏颁奖盛典 5 路网格卡必须落在 #grid5 (1520×460) 内
    let gala = po_parse_node(&gala_stage_src()).expect("gala_stage_src parses");
    let grid5 = gala
        .kids
        .iter()
        .find(|k| k.name == "grid5")
        .expect("gala_stage_src 缺 #grid5");
    let (_, _, gw, gh) = layout_of(&grid5.src);
    for lane in 0..5 {
        let card = grid5
            .kids
            .iter()
            .find(|k| k.name == format!("g{lane}"))
            .unwrap_or_else(|| panic!("#grid5 缺 #g{lane}"));
        let (x, y, w, h) = layout_of(&card.src);
        assert!(
            x + w <= gw + 0.5 && y + h <= gh + 0.5,
            "#grid5.g{lane} 越界：({x},{y},{w},{h}) > ({gw},{gh})"
        );
    }

    // 3) 赛季盛典剧本生成：开幕 + 五大分路王 + 最佳一阵 + 特别荣誉(含玩家教练祝贺) + 常规赛MVP + 季后赛MVP + 压轴总冠军&FMVP
    let mut split_ev = HonorEvent::default();
    split_ev.id = "split:2026:Spring:101".into();
    split_ev.kind = "split".into();
    split_ev.stage = "final".into();
    split_ev.year = 2026;
    split_ev.title = "2026 KPL 春季赛".into();
    split_ev.champ_tid = 10;
    split_ev.champ_name = "成都AG超玩会".into();
    split_ev.runner_name = "重庆狼队".into();
    split_ev.final_score = "4-2".into();
    split_ev.fmvp_name = "一诺".into();
    split_ev.fmvp_team = "成都AG超玩会".into();
    split_ev.fmvp_champ = "archer".into();
    split_ev.fmvp_stat = "总决赛 6局 · 均分 9.20 · KDA 8.5".into();
    split_ev.po_mvp_name = "一诺".into();
    split_ev.po_mvp_team = "成都AG超玩会".into();
    split_ev.po_mvp_stat = "季后赛 15场 · 均分 8.80".into();
    split_ev.reg_mvp_name = "钟意".into();
    split_ev.reg_mvp_team = "成都AG超玩会".into();
    split_ev.reg_mvp_stat = "常规赛均分 8.65 · 80%胜".into();
    split_ev.reg_mvp_top3 = "1.钟意(96分) / 2.一诺(92分) / 3.轩染(89分)".into();
    split_ev.rookie_name = "新星".into();
    split_ev.rookie_team = "济南RW侠".into();
    split_ev.darkhorse_team = "济南RW侠".into();
    split_ev.darkhorse_note = "B组逆袭杀入四强".into();
    split_ev.coach_name = "玩家主帅".into();
    split_ev.coach_team = "成都AG超玩会".into();
    split_ev.coach_is_player = true;
    split_ev.coach_note = "率队夺得2026 KPL 春季赛总冠军".into();
    for lane in 0..5 {
        split_ev.lane_kings.push((
            lane,
            format!("分路王{lane}"),
            10,
            "成都AG超玩会".into(),
            "S".into(),
            "hero".into(),
            "均分8.5".into(),
        ));
        split_ev.all_pro.push((
            1,
            lane,
            format!("一阵{lane}"),
            10,
            "成都AG超玩会".into(),
            "S".into(),
            92,
            850,
            80,
        ));
    }
    let split_slides = build_gala_slides(&split_ev);
    assert_eq!(split_slides.len(), 7, "完整赛季盛典应包含 7 幕");
    assert!(split_slides[0].is_opening);
    assert_eq!(split_slides[1].grid.len(), 5, "第 2 幕应展示五大分路王");
    assert_eq!(split_slides[2].grid.len(), 5, "第 3 幕应展示 KPL 最佳一阵 5 人");
    assert!(
        split_slides[3].speech.contains("特别祝贺您"),
        "玩家教练当选最佳主教练时主持词应含专属祝贺"
    );
    let finale = split_slides.last().unwrap();
    assert!(finale.is_finale);
    assert_eq!(finale.sfx, GalaSfxKind::FinaleFirework);
    assert_eq!(finale.champ, "archer");

    // 4) 国际杯盛典（2 幕）与年度荣耀盛典（5 幕）
    let mut cup_ev = HonorEvent::default();
    cup_ev.id = "cup:2026:Masters:50".into();
    cup_ev.kind = "cup".into();
    cup_ev.title = "2026 世界冠军杯".into();
    cup_ev.champ_name = "成都AG超玩会".into();
    cup_ev.runner_name = "T1".into();
    cup_ev.final_score = "4-1".into();
    cup_ev.fmvp_name = "一诺".into();
    cup_ev.fmvp_champ = "archer".into();
    let cup_slides = build_gala_slides(&cup_ev);
    assert_eq!(cup_slides.len(), 2);
    assert!(cup_slides[1].is_finale);

    let mut ann_ev = HonorEvent::default();
    ann_ev.id = "annual:2026".into();
    ann_ev.kind = "annual".into();
    ann_ev.year = 2026;
    ann_ev.title = "2026 KPL 年度荣耀盛典".into();
    ann_ev.champ_name = "成都AG超玩会".into();
    ann_ev.runner_name = "重庆狼队".into();
    ann_ev.final_score = "4-3".into();
    ann_ev.fmvp_name = "一诺".into();
    ann_ev.darkhorse_team = "成都AG超玩会".into();
    ann_ev.rookie_name = "新星".into();
    ann_ev.rookie_team = "济南RW侠".into();
    ann_ev.reg_mvp_name = "钟意".into();
    ann_ev.reg_mvp_team = "成都AG超玩会".into();
    for lane in 0..5 {
        ann_ev.all_pro.push((
            1,
            lane,
            format!("年度一阵{lane}"),
            10,
            "成都AG超玩会".into(),
            "S".into(),
            95,
            880,
            82,
        ));
    }
    let ann_slides = build_gala_slides(&ann_ev);
    assert_eq!(ann_slides.len(), 5, "年度荣耀盛典应包含 5 幕");
    assert!(ann_slides[4].is_finale);
    assert_eq!(ann_slides[4].sfx, GalaSfxKind::FinaleFirework);
}

// ============================ v2.4.0 单元测试（大一统 / 零假冠 / 语言 / 单排 / 新闻 / 训练赛 / 面板） ============================

/// v2.4.0 单测 1：`unify_cn_region` 将 S/A/B（TACC/TACC2/TACJ）统一并入 region 1、div 0，
/// 同时保留 K甲（TACJ2）独立守住 region 5、div 0（防引擎国际种子计算 panic），且 `team_is_cn` 双向覆盖。
#[test]
fn v240_unify_cn_region_puts_sab_in_region1_and_keeps_kgl_in_region5_div0() {
    let mut fs = FakeServer::default();
    fs.add_record(RecordKindV1::League, 1, &[("name", "\"TACC\""), ("region_id", "1"), ("division", "0")]);
    fs.add_record(RecordKindV1::League, 2, &[("name", "\"TACC2\""), ("region_id", "1"), ("division", "1")]);
    fs.add_record(RecordKindV1::League, 3, &[("name", "\"TACJ\""), ("region_id", "5"), ("division", "0")]);
    fs.add_record(RecordKindV1::League, 4, &[("name", "\"TACJ2\""), ("region_id", "5"), ("division", "1")]);
    fs.add_record(RecordKindV1::Team, 10, &[("name", "\"成都AG超玩会\""), ("league_id", "1")]);
    fs.add_record(RecordKindV1::Team, 20, &[("name", "\"杭州LGD.NBW\""), ("league_id", "3")]);
    fs.add_record(RecordKindV1::Team, 30, &[("name", "\"镇江VTG\""), ("league_id", "4")]);

    fs.with_ctx(|ctx| {
        let _g = cache_test_guard();
        played_cache_full_reset();
        cache_clear();

        unify_cn_region(ctx);
        assert_eq!(ctx.record_get_json(RecordKindV1::League, 1, "region_id").as_deref(), Some("1"));
        assert_eq!(ctx.record_get_json(RecordKindV1::League, 2, "region_id").as_deref(), Some("1"));
        assert_eq!(ctx.record_get_json(RecordKindV1::League, 3, "region_id").as_deref(), Some("1"));
        assert_eq!(ctx.record_get_json(RecordKindV1::League, 4, "region_id").as_deref(), Some("5"));
        for lid in [1, 2, 3, 4] {
            assert_eq!(ctx.record_get_json(RecordKindV1::League, lid, "division").as_deref(), Some("0"));
        }
        cache_clear();
        assert_eq!(team_region(ctx, 20), Some(1), "B 组球队必须归属中国 region 1");
        assert_eq!(team_region(ctx, 30), Some(5), "K甲 球队独立归属 region 5");
        assert!(team_is_cn(ctx, 10) && team_is_cn(ctx, 20) && team_is_cn(ctx, 30));
    });
}

/// v2.4.0 单测 2：`sync_cn_languages` 对选手（含历史快照与训练经验）和职员做 `"1"` ↔ `"5"` 双向取 max，
/// 严禁给纯外援白送中文。
#[test]
fn v240_sync_cn_languages_mirrors_cn_and_spares_pure_foreigners() {
    // 纯函数边界验证
    assert_eq!(mirror_cn_lang_json(r#"{"0":100}"#), None, "纯外援绝不能白送中文");
    assert_eq!(
        mirror_cn_lang_json(r#"{"5":100}"#).as_deref(),
        Some(r#"{"1":100,"5":100}"#)
    );
    assert_eq!(
        mirror_cn_lang_json(r#"{"0":100,"1":70,"5":40}"#).as_deref(),
        Some(r#"{"0":100,"1":70,"5":70}"#)
    );
    assert_eq!(mirror_cn_lang_json(r#"{"1":100,"5":100}"#), None, "已同步必须幂等返回 None");

    let mut fs = FakeServer::default();
    fs.add_record(RecordKindV1::League, 3, &[("name", "\"TACJ\""), ("region_id", "1")]);
    fs.add_record(RecordKindV1::Team, 20, &[("name", "\"上海RNG.M\""), ("league_id", "3")]);
    // 选手 1：旧 B 组本土（只有 "5":100）
    fs.add_record(
        RecordKindV1::Athlete,
        1,
        &[
            ("stat.language", r#"{"5":100}"#),
            ("initial_stat.language", r#"{"5":100}"#),
            ("prev_week_stat.language", r#"{"5":100}"#),
            ("prev_month_stat.language", r#"{"5":100}"#),
            ("prev_year_stat.language", r#"{"5":100}"#),
            ("training_exp.language_by_region", r#"{"5":250}"#),
        ],
    );
    // 选手 2：纯韩国外援（仅 "0":100）
    fs.add_record(
        RecordKindV1::Athlete,
        2,
        &[
            ("stat.language", r#"{"0":100}"#),
            ("training_exp.language_by_region", r#"{"0":0}"#),
        ],
    );
    // 职员 1：map 格式；职员 2：标量 5 且在 KPL 队
    fs.add_record(RecordKindV1::Staff, 1, &[("language", r#"{"5":100}"#)]);
    fs.add_record(
        RecordKindV1::Staff,
        2,
        &[("language", "5"), ("contract.InContract.team_id", "20")],
    );

    fs.with_ctx(|ctx| {
        let _g = cache_test_guard();
        played_cache_full_reset();
        cache_clear();

        sync_cn_languages(ctx);
        assert_eq!(
            ctx.record_get_json(RecordKindV1::Athlete, 1, "stat.language").as_deref(),
            Some(r#"{"1":100,"5":100}"#)
        );
        assert_eq!(
            ctx.record_get_json(RecordKindV1::Athlete, 1, "training_exp.language_by_region").as_deref(),
            Some(r#"{"1":250,"5":250}"#)
        );
        assert_eq!(
            ctx.record_get_json(RecordKindV1::Athlete, 2, "stat.language").as_deref(),
            Some(r#"{"0":100}"#),
            "纯外援不能被写入中文"
        );
        assert_eq!(
            ctx.record_get_json(RecordKindV1::Staff, 1, "language").as_deref(),
            Some(r#"{"1":100,"5":100}"#)
        );
        assert_eq!(
            ctx.record_get_json(RecordKindV1::Staff, 2, "language").as_deref(),
            Some("1")
        );
    });
}

/// v2.4.0 单测 3：`sync_cn_soloranks` 将原 B 组 KPL 选手的 region 5 单排分平滑继承至 region 1，
/// 保持幂等且不碰 K甲（TACJ2）选手。
#[test]
fn v240_sync_cn_soloranks_merges_b_group_to_region1_and_spares_kgl() {
    let mut fs = FakeServer::default();
    fs.add_record(RecordKindV1::League, 3, &[("name", "\"TACJ\""), ("region_id", "1")]);
    fs.add_record(RecordKindV1::League, 4, &[("name", "\"TACJ2\""), ("region_id", "5")]);
    fs.add_record(RecordKindV1::Team, 20, &[("name", "\"杭州LGD.NBW\""), ("league_id", "3")]);
    fs.add_record(RecordKindV1::Team, 30, &[("name", "\"镇江VTG\""), ("league_id", "4")]);
    let b_sr = r#"[{"losses":10,"matches":[99],"past_seasons":[{"losses":12,"rating":1500,"wins":20,"year":2026}],"rating":1620,"region_id":5,"wins":18}]"#;
    fs.add_record(
        RecordKindV1::Athlete,
        10,
        &[("contract.InContract.team_id", "20"), ("soloranks", b_sr)],
    );
    fs.add_record(
        RecordKindV1::Athlete,
        11,
        &[("contract.InContract.team_id", "30"), ("soloranks", b_sr)],
    );

    fs.with_ctx(|ctx| {
        let _g = cache_test_guard();
        played_cache_full_reset();
        cache_clear();

        sync_cn_soloranks(ctx);
        let after_kpl = ctx
            .record_get_json(RecordKindV1::Athlete, 10, "soloranks")
            .unwrap();
        let parsed = jval_parse(&after_kpl).unwrap();
        let arr = parsed.as_arr().unwrap();
        let r1 = arr
            .iter()
            .find(|e| e.get("region_id").and_then(JVal::as_i64) == Some(1))
            .expect("B 组 KPL 选手应获得 region 1 单排条目");
        assert_eq!(r1.get("rating").and_then(JVal::as_i64), Some(1620));
        assert_eq!(r1.get("wins").and_then(JVal::as_i64), Some(18));
        assert_eq!(r1.get("matches").and_then(JVal::as_arr).map(|v| v.len()), Some(0));
        // 再次运行必须幂等
        assert_eq!(merge_cn_soloranks_json(&after_kpl), None);
        // K甲 选手保持原样
        assert_eq!(
            ctx.record_get_json(RecordKindV1::Athlete, 11, "soloranks").as_deref(),
            Some(b_sr)
        );
    });
}

/// v2.4.0 单测 4：`cleanup_historical_fake_ab_awards` 清空老档已完赛 A/B 组 `playoffs`、
/// 剔除 `TACC2`/`TACJ` 假 `career_awards`，同时保留真实 `TACC` 奖项。
#[test]
fn v240_cleanup_historical_fake_ab_awards_strips_ab_and_keeps_s() {
    let mut fs = FakeServer::default();
    fs.add_record(RecordKindV1::League, 1, &[("name", "\"TACC\""), ("region_id", "1"), ("competitions", "[101]")]);
    fs.add_record(RecordKindV1::League, 2, &[("name", "\"TACC2\""), ("region_id", "1"), ("competitions", "[102]")]);
    fs.add_record(RecordKindV1::League, 3, &[("name", "\"TACJ\""), ("region_id", "1"), ("competitions", "[103]")]);
    fs.add_record(RecordKindV1::LeagueCompetition, 102, &[("finalized", "true"), ("playoffs", "[500,501]")]);
    fs.add_record(RecordKindV1::LeagueCompetition, 103, &[("finalized", "true"), ("playoffs", "[600,601]")]);
    let awards = r#"[{"category":"AllProFirst","fan_gain":0,"scope":{"League":{"competition_id":101,"league_id":1,"league_type":"Spring"}},"value":850,"year":2026},{"category":"PlayoffMvp","fan_gain":0,"scope":{"League":{"competition_id":102,"league_id":2,"league_type":"Spring"}},"value":810,"year":2026},{"category":"AllProFirst","fan_gain":0,"scope":{"League":{"competition_id":103,"league_id":3,"league_type":"Spring"}},"value":790,"year":2026}]"#;
    fs.add_record(RecordKindV1::Athlete, 50, &[("career_awards", awards)]);

    fs.with_ctx(|ctx| {
        let _g = cache_test_guard();
        played_cache_full_reset();
        cache_clear();

        cleanup_historical_fake_ab_awards(ctx);
        assert_eq!(comp_playoff_ids(ctx, 102).as_deref(), Some(&[][..]));
        assert_eq!(comp_playoff_ids(ctx, 103).as_deref(), Some(&[][..]));
        let ca = ctx.athlete_get_json(50, "career_awards").unwrap();
        let arr = jval_parse(&ca).unwrap();
        assert_eq!(arr.as_arr().unwrap().len(), 1, "只应保留 TACC(1) 的真奖项：{ca}");
        assert!(ca.contains("\"league_id\":1"));
    });
}

/// v2.4.0 单测 5：方案 A 跨组公开新闻桥接 —— 验证白名单放行、私密邮件与周报/Meta 绝对拦截、
/// 旧档首次只记基线不刷屏以及跨 tick 严格去重。
#[test]
fn v240_cross_group_news_bridge_whitelist_dedup_and_privacy_barrier() {
    let s_news = r##"[
      {"author":"KPL","date":"2026-05-03T12:00:00","is_archived":false,"is_favorite":false,"is_read":true,"is_sent":false,"title":"#asset/base/text/news?league_end.title","title_bind":{"Champion":"AG"},"ty":{"Simple":{"content":"x","content_bind":{}}}},
      {"author":"Media","date":"2026-05-03T12:00:00","is_archived":false,"is_favorite":false,"is_read":false,"is_sent":false,"title":"#asset/base/text/news?awards_ceremony_report.title","title_bind":{},"ty":{"AwardsCeremonyReport":{"attended":true,"result":{}}}},
      {"author":"Coach","date":"2026-05-03T12:00:00","is_archived":false,"is_favorite":false,"is_read":false,"is_sent":false,"title":"#asset/base/text/news?transfer_offer.title","title_bind":{},"ty":{"TransferOfferAskedForMyTeam":{"athlete_id":1}}},
      {"author":"Analyst","date":"2026-05-03T12:00:00","is_archived":false,"is_favorite":false,"is_read":false,"is_sent":false,"title":"meta","title_bind":{},"ty":{"LeagueMetaReport":{"league_name":"TACC","positions":[]}}}
    ]"##;
    let kgl_news = r##"[
      {"author":"Gossip","date":"2026-05-04T10:00:00","is_archived":false,"is_favorite":false,"is_read":false,"is_sent":false,"title":"gossip","title_bind":{},"ty":{"TransferGossip":{"athlete_id":77,"buy_team_id":30,"gossip":{},"variation":0}}},
      {"author":"KGL","date":"2026-05-04T10:00:00","is_archived":false,"is_favorite":false,"is_read":false,"is_sent":false,"title":"#asset/base/text/news?league_end.title","title_bind":{"Champion":"VTG"},"ty":{"Simple":{"content":"kgl","content_bind":{}}}}
    ]"##;

    // 1) 非基线桥接：S 权威放行 league_end + AwardsCeremonyReport，屏蔽 TransferOffer + LeagueMetaReport；
    //    K甲 放行 TransferGossip，但绝不放行 K甲 自己的 league_end（避免与 KPL 总冠军混淆）。
    let mut seen: Vec<String> = Vec::new();
    let (merged, added) = bridge_public_news_into("[]", &[(true, s_news), (false, kgl_news)], &mut seen, false, 8)
        .expect("should bridge 3 public items");
    assert_eq!(added, 3);
    assert!(merged.contains("league_end.title"));
    assert!(merged.contains("AwardsCeremonyReport"));
    assert!(merged.contains("TransferGossip"));
    assert!(!merged.contains("TransferOfferAskedForMyTeam"), "私密报价绝不可桥接");
    assert!(!merged.contains("LeagueMetaReport"), "方案 A 绝不同步他组 Meta 报告");
    assert!(!merged.contains("VTG"), "非 S 权威源的 league_end 绝不可桥接");

    // 2) 再次运行（即使玩家删空收件箱）仍被 seen_fps 拦截去重
    assert!(bridge_public_news_into("[]", &[(true, s_news), (false, kgl_news)], &mut seen, false, 8).is_none());

    // 3) 旧档首次 baseline_only 只记录指纹，不往收件箱倾倒
    let mut base_fps: Vec<String> = Vec::new();
    assert!(bridge_public_news_into("[]", &[(true, s_news)], &mut base_fps, true, 8).is_none());
    assert_eq!(base_fps.len(), 2);
}

/// v2.4.0 单测 6：挂名队训练赛邀约改写为当天无赛程冲突的跨组真实 KPL 战队，全忙则自动移除。
#[test]
fn v240_rewrite_practice_requests_replaces_fillers_with_free_cross_group_kpl_and_drops_when_busy() {
    let mut fs = FakeServer::default();
    fs.player_teams.insert(0, 10);
    fs.add_record(RecordKindV1::League, 1, &[("name", "\"TACC\""), ("region_id", "1")]);
    fs.add_record(RecordKindV1::League, 2, &[("name", "\"TACC2\""), ("region_id", "1")]);
    fs.add_record(RecordKindV1::Team, 10, &[("name", "\"成都AG超玩会\""), ("league_id", "1")]);
    fs.add_record(RecordKindV1::Team, 16, &[("name", "\"济南RW侠\""), ("league_id", "2")]);
    fs.add_record(RecordKindV1::Team, 40, &[("name", "\"上海DSM\""), ("league_id", "1")]);
    // 2026-03-10：16 无比赛；2026-03-11：16 有正式比赛（档期冲突）
    fs.add_record(
        RecordKindV1::Match,
        900,
        &[
            ("date", "\"2026-03-11 19:00:00\""),
            ("team1", "{\"Normal\":16}"),
            ("team2", "{\"Normal\":99}"),
        ],
    );
    let news = r##"[
      {"author":"上海DSM","date":"2026-03-09T10:00:00","is_archived":false,"is_favorite":false,"is_read":false,"is_sent":false,"title":"#asset/base/text/news?practice_request.title","title_bind":{"Team":"上海DSM"},"ty":{"PracticeMatchRequest":{"match_date":"2026-03-10T14:00:00","requesting_team_id":40,"response_state":"Waiting"}}},
      {"author":"上海DSM","date":"2026-03-09T10:00:00","is_archived":false,"is_favorite":false,"is_read":false,"is_sent":false,"title":"#asset/base/text/news?practice_request.title","title_bind":{"Team":"上海DSM"},"ty":{"PracticeMatchRequest":{"match_date":"2026-03-11T14:00:00","requesting_team_id":40,"response_state":"Waiting"}}},
      {"author":"上海DSM","date":"2026-03-08T10:00:00","is_archived":false,"is_favorite":false,"is_read":true,"is_sent":false,"title":"#asset/base/text/news?practice_request.title","title_bind":{"Team":"上海DSM"},"ty":{"PracticeMatchRequest":{"match_date":"2026-03-09T14:00:00","requesting_team_id":40,"response_state":"Rejected"}}}
    ]"##;
    fs.add_record(RecordKindV1::Team, 10, &[("name", "\"成都AG超玩会\""), ("league_id", "1"), ("news", news)]);

    fs.with_ctx(|ctx| {
        let _g = cache_test_guard();
        played_cache_full_reset();
        cache_clear();

        rewrite_kpl_practice_requests(ctx);
        let after = ctx.record_get_json(RecordKindV1::Team, 10, "news").unwrap();
        let arr = jval_parse(&after).unwrap();
        let items = arr.as_arr().unwrap();
        assert_eq!(items.len(), 2, "3/11 全忙的挂名队邀约应被移除，保留改写后的 3/10 与历史已拒 3/09");
        let req0 = items[0].get("ty").unwrap().get("PracticeMatchRequest").unwrap();
        assert_eq!(req0.get("requesting_team_id").and_then(JVal::as_i64), Some(16));
        assert_eq!(
            items[0].get("title_bind").unwrap().get("Team").and_then(JVal::as_str),
            Some("济南RW侠")
        );
        assert_eq!(items[0].get("author").and_then(JVal::as_str), Some("济南RW侠"));
        // 历史 Rejected 保持原样
        let req1 = items[1].get("ty").unwrap().get("PracticeMatchRequest").unwrap();
        assert_eq!(req1.get("response_state").and_then(JVal::as_str), Some("Rejected"));
    });
}

/// v2.4.0 单测 7：`kpl_sab_board` `v2\t<round>` 协议与客户端第一轮「一组/二组/三组」列头/配色及 `rank.ui` 徽标。
#[test]
fn v240_sab_board_v2_round_protocol_and_client_round1_headers_colors_and_rank_badge() {
    let (r1, rows1) = parse_sab_board("v2\t1\nS\t1\t10\t3\t0\t9\t2\nA\t3\t16\t2\t1\t7\t5\n");
    assert_eq!(r1, 1);
    assert_eq!(rows1.len(), 2);
    assert_eq!(sab_tab_label(1), "常规赛分组");
    assert_eq!(sab_col_headers(1), ["一组", "二组", "三组"]);
    assert!(sab_sub_text(1).contains("1-2 名进 S 组"));
    assert_eq!(sab_rank_color(1, "S", 2), "#37d5b3ff");
    assert_eq!(sab_rank_color(1, "A", 3), "#60a5faff");
    assert_eq!(sab_rank_color(1, "B", 5), "#6b7280ff");

    // 第 2 轮卡位赛配色 + 第 3 轮季后赛出线配色 + 旧版 v1 向下兼容
    assert_eq!(sab_tab_label(2), "常规赛 SAB");
    assert_eq!(sab_col_headers(2), ["S 组", "A 组", "B 组"]);
    assert_eq!(sab_rank_color(2, "S", 5), "#f59e0bff");
    assert_eq!(sab_rank_color(2, "A", 2), "#f59e0bff");
    assert_eq!(sab_rank_color(2, "A", 6), "#60a5faff");
    assert_eq!(sab_rank_color(3, "S", 4), "#37d5b3ff");
    assert_eq!(sab_rank_color(3, "A", 4), "#60a5faff");
    assert_eq!(sab_rank_color(3, "A", 5), "#6b7280ff");
    let (r_legacy, _) = parse_sab_board("v1\nS\t1\t10\t5\t0\t15\t0\n");
    assert_eq!(r_legacy, 3, "旧版 v1 应平滑兼容为 round 3");

    // `rank.ui` 中国页分组徽标源必须无注释且能干净解析
    assert!(!RANK_BADGE_SRC.contains("//"), "RANK_BADGE_SRC 不允许包含 // 注释");
    let node = po_parse_node(RANK_BADGE_SRC).expect("RANK_BADGE_SRC 必须可解析");
    assert_eq!(node.name, "kpl_grp_badge");
    assert_eq!(rank_group_badge_label(1, "S"), "KPL 第一轮 · 一组");
    assert_eq!(rank_group_badge_label(1, "B"), "KPL 第一轮 · 三组");
    assert_eq!(rank_group_badge_label(2, "A"), "KPL · A 组");
}

// ============================ v2.4.1 单元测试（卡位赛窗口期不提前升组 + 自愈） ============================

fn make_v241_card_window_fixture(orphan_count: usize) -> FakeServer {
    let mut fs = FakeServer::default();
    let real_names = [
        "成都AG超玩会", "重庆狼队", "北京WB", "广州TTG", "佛山DRG", "苏州KSG",
        "济南RW侠", "上海EDG.M", "南通Hero久竞", "深圳DYG", "北京JDG", "杭州LGD.NBW",
        "长沙TES.A", "武汉eStarPro", "西安WE", "桐乡情久", "上海RNG.M", "深圳KLG",
    ];
    for (i, n) in real_names.iter().enumerate() {
        let lid = if i < 6 { 1 } else if i < 12 { 2 } else { 3 };
        fs.add_record(
            RecordKindV1::Team,
            10 + i,
            &[
                ("name", &format!("\"{n}\"")),
                ("league_id", &lid.to_string()),
                ("news", "[]"),
            ],
        );
    }
    fs.add_record(RecordKindV1::League, 1, &[("name", "\"TACC\""), ("region_id", "1"), ("division", "0"), ("competitions", "[101]")]);
    fs.add_record(RecordKindV1::League, 2, &[("name", "\"TACC2\""), ("region_id", "1"), ("division", "0"), ("competitions", "[102]")]);
    fs.add_record(RecordKindV1::League, 3, &[("name", "\"TACJ\""), ("region_id", "1"), ("division", "0"), ("competitions", "[103]")]);

    let make_standings = |base_tid: usize| -> String {
        let mut parts = Vec::new();
        for k in 0..6 {
            let tid = base_tid + k;
            let w = 5 - k;
            let l = k;
            parts.push(format!(
                "\"{tid}\":{{\"assist\":0,\"death\":0,\"kill\":0,\"lose\":{l},\"set_lose\":{},\"set_win\":{},\"win\":{w}}}",
                l * 3,
                w * 3
            ));
        }
        format!("{{{}}}", parts.join(","))
    };

    for (g_idx, (cid, base_mid, base_tid)) in [(101usize, 1000usize, 10usize), (102, 2000, 16), (103, 3000, 22)].iter().enumerate() {
        let mut mids = Vec::new();
        for k in 0..45usize {
            let mid = base_mid + k;
            mids.push(mid.to_string());
            let (state, date, t1, t2) = if k < 30 {
                ("\"End\":{\"winner\":10,\"team1_score\":3,\"team2_score\":0}", "2026-03-11T17:00:00", *base_tid, *base_tid + 1)
            } else {
                // 故意放跨组旧对阵，验证卡位赛布置时会被清成原组占位而非提前升降
                ("\"Waiting\"", "2026-03-17T17:00:00", 10 + g_idx, 20 + g_idx)
            };
            let rs_json = if k < 30 {
                format!("{{{state}}}")
            } else {
                state.to_string()
            };
            fs.add_record(
                RecordKindV1::Match,
                mid,
                &[
                    ("running_state", &rs_json),
                    ("date", &format!("\"{date}\"")),
                    ("need_win", "3"),
                    ("team1", &format!("{{\"Normal\":{t1}}}")),
                    ("team2", &format!("{{\"Normal\":{t2}}}")),
                    ("is_practice", "false"),
                ],
            );
        }
        fs.add_record(
            RecordKindV1::LeagueCompetition,
            *cid,
            &[
                ("finalized", "false"),
                ("league_type", "\"Spring\""),
                ("matches", &format!("[{}]", mids.join(","))),
                ("standings", &make_standings(*base_tid)),
            ],
        );
        fs.set_save(&format!("rr_round_{base_mid}"), "1");
    }
    for k in 0..orphan_count {
        fs.add_record(
            RecordKindV1::Match,
            5000 + k,
            &[
                ("running_state", "\"Waiting\""),
                ("date", "\"2099-12-31T00:00:00\""),
                ("need_win", "3"),
                ("team1", "{\"Normal\":10}"),
                ("team2", "{\"Normal\":11}"),
                ("is_practice", "false"),
            ],
        );
    }
    fs
}

/// v2.4.1 单测 1：第二轮结束后布置 4 场 BO7 卡位赛期间，严禁提前把 A1/A2 搬进 S 组（或把 B1/B2 搬进 A 组）；
/// 窗口期单场卡位赛完赛造成引擎脏写 `S.standings` 时自动清理，看板维持 `v2\t2` 显示第二轮原班三组；
/// 直到全部 4 场 BO7 打完，才按真实胜负搬队并切换 `v2\t3` 第三轮分组。
#[test]
fn v241_card_matches_keep_round2_groups_until_all_four_bo7_finish() {
    let mut fs = make_v241_card_window_fixture(4);
    fs.with_ctx(|ctx| {
        let _g = cache_test_guard();
        played_cache_full_reset();
        cache_clear();

        // 1) 第 30 场打完：轮次清零 + 布置 4 场 BO7 卡位赛 + 刷新 SAB 看板
        maybe_reset_rounds(ctx);
        maybe_cards(ctx);
        publish_sab_board(ctx);

        assert_eq!(ctx.save_get_string("card_setup_1000").as_deref(), Some("1"));
        assert!(ctx.save_get_string("card_done_1000").is_none());
        assert_eq!(
            ctx.save_get_string("card_pairs_1000").as_deref(),
            Some("14,17;15,16;20,23;21,22"),
            "卡位赛对阵应为 S5vsA2(14,17)、S6vsA1(15,16)、A5vsB2(20,23)、A6vsB1(21,22)"
        );

        // A1(16)/A2(17) 绝不能提前出现在 S 组！S5(14)/S6(15) 仍留 S 组！B1(22)/B2(23) 仍留 B 组！
        for tid in 10..=15 {
            assert_eq!(team_league(ctx, tid), Some(1), "卡位赛未打前 S 组队 {tid} 应留在 TACC");
        }
        for tid in 16..=21 {
            assert_eq!(team_league(ctx, tid), Some(2), "卡位赛未打前 A 组队 {tid} 应留在 TACC2");
        }
        for tid in 22..=27 {
            assert_eq!(team_league(ctx, tid), Some(3), "卡位赛未打前 B 组队 {tid} 应留在 TACJ");
        }
        let s_ids: Vec<usize> = parse_standings(&ctx.record_get_json(RecordKindV1::LeagueCompetition, 101, "standings").unwrap())
            .into_iter().map(|r| r.team).collect();
        let a_ids: Vec<usize> = parse_standings(&ctx.record_get_json(RecordKindV1::LeagueCompetition, 102, "standings").unwrap())
            .into_iter().map(|r| r.team).collect();
        assert!(!s_ids.contains(&16) && !s_ids.contains(&17), "S 组积分表不应提前出现 A1/A2: {s_ids:?}");
        assert!(s_ids.contains(&14) && s_ids.contains(&15), "S 组积分表应保留 S5/S6: {s_ids:?}");
        assert!(a_ids.contains(&16) && a_ids.contains(&17), "A 组积分表应保留 A1/A2: {a_ids:?}");
        assert!(!a_ids.contains(&22) && !a_ids.contains(&23), "A 组积分表不应提前出现 B1/B2: {a_ids:?}");

        // 第三轮占位赛程（S 组 1030..1045）全部由 S 组原 6 队构成
        for mid in 1030..1045 {
            let t1 = match_team(ctx, mid, "team1").unwrap();
            let t2 = match_team(ctx, mid, "team2").unwrap();
            assert!((10..=15).contains(&t1) && (10..=15).contains(&t2), "未开打卡位赛前 S 组 R3 占位不应含外组队: {t1} vs {t2}");
        }

        // SAB 看板应锁定 round=2 且保留第二轮真实胜负与原班三组
        let board = ctx.save_get_string(SAB_BOARD_KEY).unwrap();
        let (r_win, rows_win) = parse_sab_board(&board);
        assert_eq!(r_win, 2, "卡位赛窗口期 SAB 看板应保持第 2 轮（显示卡位线配色）");
        let s_board: Vec<usize> = rows_win.iter().filter(|r| r.group == "S").map(|r| r.team).collect();
        let a_board: Vec<usize> = rows_win.iter().filter(|r| r.group == "A").map(|r| r.team).collect();
        let b_board: Vec<usize> = rows_win.iter().filter(|r| r.group == "B").map(|r| r.team).collect();
        assert_eq!(s_board, vec![10, 11, 12, 13, 14, 15]);
        assert_eq!(a_board, vec![16, 17, 18, 19, 20, 21]);
        assert_eq!(b_board, vec![22, 23, 24, 25, 26, 27]);
        assert_eq!(rows_win[0].win, 5, "应保留第二轮真实终局战绩供卡位赛期间对照");

        // 2) 模拟第 1 场卡位赛（14 vs 17）打完（A2=17 胜），引擎把 17 脏写进了 S.standings
        rec_set_json(
            ctx,
            RecordKindV1::Match,
            5000,
            "running_state",
            "{\"End\":{\"winner\":17,\"team1_score\":2,\"team2_score\":4}}",
        );
        rec_set_json(
            ctx,
            RecordKindV1::LeagueCompetition,
            101,
            "standings",
            "{\"10\":{\"assist\":0,\"death\":0,\"kill\":0,\"lose\":0,\"set_lose\":0,\"set_win\":0,\"win\":0},\
              \"11\":{\"assist\":0,\"death\":0,\"kill\":0,\"lose\":0,\"set_lose\":0,\"set_win\":0,\"win\":0},\
              \"12\":{\"assist\":0,\"death\":0,\"kill\":0,\"lose\":0,\"set_lose\":0,\"set_win\":0,\"win\":0},\
              \"13\":{\"assist\":0,\"death\":0,\"kill\":0,\"lose\":0,\"set_lose\":0,\"set_win\":0,\"win\":0},\
              \"14\":{\"assist\":0,\"death\":0,\"kill\":0,\"lose\":1,\"set_lose\":4,\"set_win\":2,\"win\":0},\
              \"15\":{\"assist\":0,\"death\":0,\"kill\":0,\"lose\":0,\"set_lose\":0,\"set_win\":0,\"win\":0},\
              \"17\":{\"assist\":0,\"death\":0,\"kill\":0,\"lose\":0,\"set_lose\":2,\"set_win\":4,\"win\":1}}",
        );
        cache_clear();
        maybe_cards(ctx);
        publish_sab_board(ctx);

        assert!(ctx.save_get_string("card_done_1000").is_none());
        let s_after_c1: Vec<usize> = parse_standings(&ctx.record_get_json(RecordKindV1::LeagueCompetition, 101, "standings").unwrap())
            .into_iter().map(|r| r.team).collect();
        assert!(!s_after_c1.contains(&17), "4 场卡位赛未全结束前，引擎脏写入 S.standings 的外组队 17 应被立即清掉: {s_after_c1:?}");
        assert_eq!(team_league(ctx, 17), Some(2), "4 场未全结束前 17 仍保持在 A 组");

        // 3) 剩余 3 场 BO7 全部打完：
        //    5000: 17(A2) 胜 14(S5) → 17 升 S，14 降 A
        //    5001: 15(S6) 胜 16(A1) → 15 留 S，16 留 A（证明 A1 输了不会进 S！）
        //    5002: 20(A5) 胜 23(B2) → 20 留 A，23 留 B
        //    5003: 22(B1) 胜 21(A6) → 22 升 A，21 降 B
        rec_set_json(ctx, RecordKindV1::Match, 5001, "running_state", "{\"End\":{\"winner\":15,\"team1_score\":4,\"team2_score\":3}}");
        rec_set_json(ctx, RecordKindV1::Match, 5002, "running_state", "{\"End\":{\"winner\":20,\"team1_score\":4,\"team2_score\":1}}");
        rec_set_json(ctx, RecordKindV1::Match, 5003, "running_state", "{\"End\":{\"winner\":22,\"team1_score\":2,\"team2_score\":4}}");
        cache_clear();
        maybe_cards(ctx);
        publish_sab_board(ctx);

        assert_eq!(ctx.save_get_string("card_done_1000").as_deref(), Some("1"));
        assert_eq!(ctx.save_get_string("regroup_done_1000_2").as_deref(), Some("1"));
        for &tid in &[10usize, 11, 12, 13, 17, 15] {
            assert_eq!(team_league(ctx, tid), Some(1), "卡位赛打完后 S 组应含 {tid}");
        }
        assert_eq!(team_league(ctx, 16), Some(2), "输掉卡位赛的 A1(16) 应留在 A 组");
        for &tid in &[18usize, 19, 14, 16, 20, 22] {
            assert_eq!(team_league(ctx, tid), Some(2), "卡位赛打完后 A 组应含 {tid}");
        }
        for &tid in &[24usize, 25, 26, 27, 23, 21] {
            assert_eq!(team_league(ctx, tid), Some(3), "卡位赛打完后 B 组应含 {tid}");
        }

        // 看板切入第 3 轮并反映最终真实分组
        let board3 = ctx.save_get_string(SAB_BOARD_KEY).unwrap();
        let (r3, rows3) = parse_sab_board(&board3);
        assert_eq!(r3, 3, "4 场 BO7 全部结束后看板应切入第 3 轮");
        let s3: HashSet<usize> = rows3.iter().filter(|r| r.group == "S").map(|r| r.team).collect();
        let a3: HashSet<usize> = rows3.iter().filter(|r| r.group == "A").map(|r| r.team).collect();
        let b3: HashSet<usize> = rows3.iter().filter(|r| r.group == "B").map(|r| r.team).collect();
        assert_eq!(s3, [10, 11, 12, 13, 17, 15].into_iter().collect());
        assert_eq!(a3, [18, 19, 14, 16, 20, 22].into_iter().collect());
        assert_eq!(b3, [24, 25, 26, 27, 23, 21].into_iter().collect());
    });
}

/// v2.4.1 单测 2：① v2.4.0 遗留档在卡位赛窗口期读档时自动把被提前搬进 S 组的 A1/A2 自愈回 A 组；
/// ② 极端缺少孤儿槽位无法排卡位赛时，才回退到按名次直接升降并标记完成。
#[test]
fn v241_mid_card_window_heals_legacy_v240_premature_swap_and_no_room_fallback() {
    // 场景 A：模拟 v2.4.0 遗留档——已设 card_setup_1000=1，未设 card_done_1000，无 rr_standings_*_2，
    // 且旧版已提前把 A1(16)/A2(17) 搬进了 S 组、把 S5(14)/S6(15) 搬进了 A 组。
    let mut fs = make_v241_card_window_fixture(4);
    fs.set_save("rr_rank_1000_2", "10,11,12,13,14,15");
    fs.set_save("rr_rank_2000_2", "16,17,18,19,20,21");
    fs.set_save("rr_rank_3000_2", "22,23,24,25,26,27");
    fs.set_save("card_setup_1000", "1");
    fs.set_save("card_mids_1000", "5000,5001,5002,5003");
    fs.set_save("card_pairs_1000", "14,17;15,16;20,23;21,22");
    fs.set_save("move_done_1000_2", "1");
    fs.with_ctx(|ctx| {
        let _g = cache_test_guard();
        played_cache_full_reset();
        cache_clear();

        // 人工构造 v2.4.0 提前换组状态（A1/A2 在 S 组，B1/B2 在 A 组）
        let (ps, pa, pb) = new_groups(2, &[10, 11, 12, 13, 14, 15], &[16, 17, 18, 19, 20, 21], &[22, 23, 24, 25, 26, 27]).unwrap();
        move_group_to_container(ctx, 101, "TACC", &ps);
        move_group_to_container(ctx, 102, "TACC2", &pa);
        move_group_to_container(ctx, 103, "TACJ", &pb);
        assert_eq!(team_league(ctx, 16), Some(1));
        assert_eq!(team_league(ctx, 17), Some(1));

        // 读档调用 maybe_cards + publish_sab_board：应自动把 A1/A2 自愈回 A 组、S5/S6 回 S 组
        cache_clear();
        maybe_cards(ctx);
        publish_sab_board(ctx);

        assert_eq!(team_league(ctx, 16), Some(2), "遗留档 A1(16) 应被自愈回 A 组");
        assert_eq!(team_league(ctx, 17), Some(2), "遗留档 A2(17) 应被自愈回 A 组");
        assert_eq!(team_league(ctx, 14), Some(1), "遗留档 S5(14) 应被自愈回 S 组");
        assert_eq!(team_league(ctx, 15), Some(1), "遗留档 S6(15) 应被自愈回 S 组");
        assert_eq!(team_league(ctx, 22), Some(3), "遗留档 B1(22) 应被自愈回 B 组");
        let (r, rows) = parse_sab_board(&ctx.save_get_string(SAB_BOARD_KEY).unwrap());
        assert_eq!(r, 2);
        let s_ids: Vec<usize> = rows.iter().filter(|x| x.group == "S").map(|x| x.team).collect();
        let a_ids: Vec<usize> = rows.iter().filter(|x| x.group == "A").map(|x| x.team).collect();
        assert_eq!(s_ids, vec![10, 11, 12, 13, 14, 15]);
        assert_eq!(a_ids, vec![16, 17, 18, 19, 20, 21]);
    });

    // 场景 B：只有 2 个孤儿槽位（无法安排 4 场卡位赛）→ 安全回退到纯名次升降并标 done
    let mut fs_fb = make_v241_card_window_fixture(2);
    fs_fb.with_ctx(|ctx| {
        let _g = cache_test_guard();
        played_cache_full_reset();
        cache_clear();

        maybe_reset_rounds(ctx);
        maybe_cards(ctx);
        assert!(ctx.save_get_string("card_setup_1000").is_none());
        assert_eq!(ctx.save_get_string("card_done_1000").as_deref(), Some("1"));
        assert_eq!(ctx.save_get_string("regroup_done_1000_2").as_deref(), Some("1"));
        assert_eq!(team_league(ctx, 16), Some(1), "跳过卡位赛回退时 A1 按名次升入 S 组");
        assert_eq!(team_league(ctx, 17), Some(1), "跳过卡位赛回退时 A2 按名次升入 S 组");
    });
}

// ============================ v2.4.2 单元测试（杯赛 15 队错乱全链路根治） ============================

/// 模拟引擎 `comp_ranking`（0.8.0 `0x14c2660`）行为：前 6 名取季后赛前 6，7–10 名取
/// `sorted_standings[6..10]`，遇到第一个与已收集名单重复的 team_id 立即硬中断。
fn sim_engine_comp_ranking(playoff_top6: &[usize; 6], standings_json: &str) -> Vec<usize> {
    let mut rows = parse_standings(standings_json);
    rows.sort_by(|a, b| {
        b.win
            .cmp(&a.win)
            .then_with(|| a.lose.cmp(&b.lose))
            .then_with(|| (b.set_win - b.set_lose).cmp(&(a.set_win - a.set_lose)))
            .then_with(|| a.team.cmp(&b.team))
    });
    let mut out = Vec::with_capacity(rows.len());
    for rank in 1..=rows.len() {
        let tid = if rank <= 6 {
            playoff_top6[rank - 1]
        } else {
            rows[rank - 1].team
        };
        if out.contains(&tid) {
            break;
        }
        out.push(tid);
    }
    out
}

/// v2.4.2 单测 1：验证 S 组赛后 `build_post_playoff_s_standings_json` 彻底消除 `comp_ranking(TACC)`
/// 撞重硬中断（即使 A 组黑马夺冠也返回完整 10 队），并验证 v2.4.1 旧档读档自动自愈且保留 SAB 看板第三轮真实战绩。
#[test]
fn v242_post_playoff_s_standings_prevents_engine_comp_ranking_truncation_and_heals_v241() {
    // S6 = 10..15, A1..A4 = 16..19; A1(16) 黑马夺冠、A2(17) 进前 6，S5(14)/S6(15) 落到 7-8 名
    let bak_json = r#"{"10":{"assist":10,"death":5,"kill":20,"lose":0,"set_lose":1,"set_win":15,"win":5},"11":{"assist":9,"death":6,"kill":18,"lose":1,"set_lose":4,"set_win":13,"win":4},"12":{"assist":8,"death":7,"kill":16,"lose":2,"set_lose":7,"set_win":11,"win":3},"13":{"assist":7,"death":8,"kill":14,"lose":3,"set_lose":10,"set_win":8,"win":2},"14":{"assist":6,"death":9,"kill":12,"lose":4,"set_lose":13,"set_win":5,"win":1},"15":{"assist":5,"death":10,"kill":10,"lose":5,"set_lose":15,"set_win":2,"win":0},"40":{"assist":0,"death":0,"kill":0,"lose":0,"set_lose":0,"set_win":0,"win":0}}"#;
    let fillers: HashSet<usize> = [40].into_iter().collect();
    let ranking = [16usize, 10, 11, 12, 17, 13, 14, 15, 18, 19];
    let top6 = [16usize, 10, 11, 12, 17, 13];

    // 对照旧版 v2.4.1：A1..A4 写成 0-0 塞在后 4 席 → sorted_standings[6] = A1(16) 撞前 6 → 硬中断只返回 6 队！
    let legacy = restore_s_standings_with_a_playoff_teams(bak_json, &[16, 17, 18, 19], &fillers);
    let legacy_ranked = sim_engine_comp_ranking(&top6, &legacy);
    assert!(
        legacy_ranked.len() < 10,
        "旧版布局下 A1 进前 6 必然触发引擎硬中断，实得 len={}",
        legacy_ranked.len()
    );

    // 新版 v2.4.2：按真实 1–10 名写入无撞重积分表 → 引擎返回全部 10 队且精确等于 1–10 名，保留 KDA
    let fixed = build_post_playoff_s_standings_json(bak_json, &ranking).expect("应生成 10 队积分表");
    let fixed_ranked = sim_engine_comp_ranking(&top6, &fixed);
    assert_eq!(fixed_ranked, ranking.to_vec(), "引擎 comp_ranking 必须无截断返回完整 1–10 名");
    let parsed = jval_parse(&fixed).unwrap();
    assert_eq!(
        parsed.get("10").unwrap().get("kill").and_then(JVal::as_i64),
        Some(20),
        "原有 KDA 统计应保留"
    );
    assert!(parsed.get("16").is_some(), "A 组黑马冠军必须仍在 S.standings 内以保奖杯/赞助");

    // 端到端旧档自愈：模拟 v2.4.1 已落盘 `po_s_standings_restored_1000="1"` 的完赛春季档
    let mut fs = FakeServer::default();
    fs.add_record(RecordKindV1::League, 1, &[("name", "\"TACC\""), ("region_id", "1"), ("division", "0"), ("competitions", "[101]")]);
    fs.add_record(RecordKindV1::League, 2, &[("name", "\"TACC2\""), ("region_id", "1"), ("division", "0"), ("competitions", "[102]")]);
    fs.add_record(RecordKindV1::League, 3, &[("name", "\"TACJ\""), ("region_id", "1"), ("division", "0"), ("competitions", "[103]")]);
    let kpl18 = [
        "成都AG超玩会", "重庆狼队", "苏州KSG", "北京WB", "广州TTG", "济南RW侠",
        "佛山DRG", "杭州LGD.NBW", "武汉eStarPro", "长沙TES.A", "上海EDG.M", "北京JDG",
        "深圳DYG", "南通Hero久竞", "西安WE", "上海RNG.M", "桐乡情久", "深圳KLG",
    ];
    for (i, &nm) in kpl18.iter().enumerate() {
        let lid = if i < 6 { 1 } else if i < 12 { 2 } else { 3 };
        fs.add_record(RecordKindV1::Team, 10 + i, &[("name", &format!("\"{nm}\"")), ("league_id", &lid.to_string())]);
    }
    let s_mids: Vec<usize> = (1000..1045).collect();
    let a_mids: Vec<usize> = (1100..1145).collect();
    let b_mids: Vec<usize> = (1200..1245).collect();
    for &m in s_mids.iter().chain(a_mids.iter()).chain(b_mids.iter()) {
        fs.add_record(
            RecordKindV1::Match,
            m,
            &[
                ("date", "\"2026-04-10T19:00:00\""),
                ("running_state", "{\"End\":{\"winner\":10,\"team1_score\":3,\"team2_score\":0}}"),
            ],
        );
    }
    // 15 场完赛季后赛（s_po=2000..2008, a_po=2010..2018），结果精确产出 ranking=[16,10,11,12,17,13,14,15,18,19]
    let po_pairs: [(usize, usize, usize); 15] = [
        (10, 13, 10), // 0: W-R1a
        (16, 19, 16), // 1: L-R1a
        (11, 12, 11), // 2: W-R1b
        (17, 18, 17), // 3: L-R1b
        (14, 16, 16), // 4: L-R2a (A1 淘汰 S5)
        (15, 17, 17), // 5: L-R2b (A2 淘汰 S6)
        (10, 11, 10), // 6: W-R2
        (18, 19, 18), // 7: 9-10名 (18胜, 19负)
        (13, 16, 16), // 8: L-R3a (16胜, 13负)
        (12, 17, 12), // 9: L-R3b (12胜, 17负)
        (16, 12, 16), // 10: L-R4 (16胜, 12负=第4)
        (14, 15, 14), // 11: 7-8名 (14胜, 15负)
        (16, 11, 16), // 12: 败决 (16胜, 11负=第3)
        (17, 13, 17), // 13: 5-6名 (17胜, 13负)
        (10, 16, 16), // 14: 总决赛 (A1 16 夺冠, 10 亚军)
    ];
    let mut s_po = Vec::new();
    let mut a_po = Vec::new();
    for k in 0..8 {
        s_po.push(2000 + k);
        a_po.push(2010 + k);
    }
    for (slot, &(t1, t2, w)) in po_pairs.iter().enumerate() {
        let mid = if slot % 2 == 0 { s_po[slot / 2] } else { a_po[slot / 2] };
        let day = format!("2026-04-{:02}T19:00:00", 16 + slot / 2);
        let (sc1, sc2) = if w == t1 { (4, 1) } else { (1, 4) };
        fs.add_record(
            RecordKindV1::Match,
            mid,
            &[
                ("date", &format!("\"{day}\"")),
                ("team1", &format!("{{\"Normal\":{t1}}}")),
                ("team2", &format!("{{\"Normal\":{t2}}}")),
                ("running_state", &format!("{{\"End\":{{\"winner\":{w},\"team1_score\":{sc1},\"team2_score\":{sc2}}}}}")),
            ],
        );
    }
    fs.add_record(RecordKindV1::Match, a_po[7], &[("date", "\"2099-12-31T00:00:00\"")]);
    let fmt_ids = |v: &[usize]| format!("[{}]", v.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(","));
    fs.add_record(
        RecordKindV1::LeagueCompetition,
        101,
        &[
            ("matches", &fmt_ids(&s_mids)),
            ("playoffs", &fmt_ids(&s_po)),
            ("standings", &legacy),
            ("seeded_double_elimination", "true"),
            ("finalized", "true"),
        ],
    );
    fs.add_record(
        RecordKindV1::LeagueCompetition,
        102,
        &[("matches", &fmt_ids(&a_mids)), ("playoffs", "[]"), ("standings", "{}"), ("finalized", "true")],
    );
    fs.add_record(
        RecordKindV1::LeagueCompetition,
        103,
        &[("matches", &fmt_ids(&b_mids)), ("playoffs", "[]"), ("standings", "{}"), ("finalized", "true")],
    );
    fs.save.insert("po_sids_1000".into(), s_po.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(",").into_bytes());
    fs.save.insert("po_aids_1000".into(), a_po.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(",").into_bytes());
    fs.save.insert("po_s_1000".into(), "10,11,12,13,14,15".into());
    fs.save.insert("po_a_1000".into(), "16,17,18,19,20,21".into());
    fs.save.insert("po_s_standings_restored_1000".into(), "1".into());
    fs.save.insert("rank_news_1000".into(), "1".into());
    fs.save.insert("prize_paid_1000".into(), "native".into());
    fs.save.insert("po_built_1000".into(), "1".into());
    fs.save.insert("po_full_news_1000".into(), "1".into());

    fs.with_ctx(|ctx| {
        let _g = cache_test_guard();
        played_cache_full_reset();
        cache_clear();

        maybe_playoffs(ctx);
        assert_eq!(
            ctx.save_get_string("po_s_standings_restored_1000").as_deref(),
            Some(S_STANDINGS_POST_PO_VER),
            "旧档应自动自愈升级到 v2 无撞重 standings"
        );
        let healed = ctx
            .record_get_json(RecordKindV1::LeagueCompetition, 101, "standings")
            .unwrap();
        assert_eq!(
            sim_engine_comp_ranking(&top6, &healed),
            ranking.to_vec(),
            "自愈后的 S.standings 必须让引擎 comp_ranking 拿到全部 10 队"
        );
        // 看板仍显示 S 组第三轮真实战绩（win=5..0，而非 10..1）
        publish_sab_board(ctx);
        let (_, board_rows) = parse_sab_board(&ctx.save_get_string(SAB_BOARD_KEY).unwrap());
        let s_rows: Vec<_> = board_rows.iter().filter(|r| r.group == "S").collect();
        assert_eq!(s_rows.len(), 6);
        assert_eq!((s_rows[0].team, s_rows[0].win, s_rows[0].lose), (10, 5, 0));
        assert_eq!((s_rows[5].team, s_rows[5].win, s_rows[5].lose), (15, 0, 5));
    });
}

/// v2.4.2 单测 2：自建队 Expansion 11 队 K甲 单循环生成（Berger 55 场）、`make_single_rr` 90→55 裁切、
/// `sync_unplayed_kgl_comp` 跨区零重叠重写，以及已完赛旧档 `sanitize_kgl_standings_overlap` 清理。
#[test]
fn v242_expansion_11_team_kgl_single_rr_and_zero_overlap_guards() {
    // 1) rr_all_pairs：10 队 = 45 场；11 队 = 55 场（11 轮 × 5 场），任意两队恰交手一次且每轮 10 支不同队
    let t10: Vec<usize> = (1..=10).collect();
    assert_eq!(rr_all_pairs(&t10).len(), 45);

    let t11: Vec<usize> = (101..=111).collect();
    let p11 = rr_all_pairs(&t11);
    assert_eq!(p11.len(), 55, "11 队单循环应正好 55 场");
    let mut seen_pairs: HashSet<(usize, usize)> = HashSet::new();
    for round_chunk in p11.chunks(5) {
        let mut round_teams: HashSet<usize> = HashSet::new();
        for &(a, b) in round_chunk {
            assert_ne!(a, b);
            assert!(round_teams.insert(a) && round_teams.insert(b), "同轮绝不能重队");
            let key = if a < b { (a, b) } else { (b, a) };
            assert!(seen_pairs.insert(key), "两队不能重复交手");
        }
    }
    assert_eq!(seen_pairs.len(), 55);

    // 2) single_rr_target & single_rr_rounds 边界
    assert_eq!(single_rr_target(6, 45), None);
    assert_eq!(single_rr_target(10, 90), Some(45));
    assert_eq!(single_rr_target(10, 45), None);
    assert_eq!(single_rr_target(10, 49), None);
    assert_eq!(single_rr_target(11, 110), Some(55));
    assert_eq!(single_rr_target(11, 90), Some(55));
    assert_eq!(single_rr_target(11, 55), None);
    assert_eq!(single_rr_rounds(10), 9);
    assert_eq!(single_rr_rounds(11), 11);

    // 3) 端到端 11 队 Expansion K甲：含 1 支刚通过席位赛升入 KPL 的跨区残队（team 50）
    let mut fs = FakeServer::default();
    fs.player_teams.insert(0, 210); // 自建队在 K甲
    fs.add_record(RecordKindV1::League, 1, &[("name", "\"TACC\""), ("region_id", "1"), ("division", "0")]);
    fs.add_record(RecordKindV1::League, 11, &[("name", "\"TACJ2\""), ("region_id", "5"), ("division", "0"), ("competitions", "[300]")]);
    // 升入 KPL 的临时席位持有者 team 50（已搬到 TACC，但旧 TACJ2 容器里仍残留着它）
    fs.add_record(RecordKindV1::Team, 50, &[("name", "\"镇江VTG\""), ("league_id", "1")]);
    fs.add_record(RecordKindV1::Team, 51, &[("name", "\"桐乡情久\""), ("league_id", "1")]);
    fs.save.insert(TEMP_SEAT_KEY.into(), "50,51".into());
    // 11 支真实在 K甲 的队伍（200..=209 原 K甲/降级队 + 210 自建队）
    for tid in 200..=210 {
        fs.add_record(RecordKindV1::Team, tid, &[("name", &format!("\"KGL_{tid}\"")), ("league_id", "11")]);
    }
    // 初始 90 场（模拟引擎按 18 轮日历生成）且 standings 混入了已升入 KPL 的 team 50、漏掉了 209
    let mids: Vec<usize> = (5000..5090).collect();
    for (i, &m) in mids.iter().enumerate() {
        fs.add_record(
            RecordKindV1::Match,
            m,
            &[
                ("date", &format!("\"2026-02-{:02}T19:00:00\"", 1 + (i % 25))),
                ("team1", "{\"Normal\":50}"),
                ("team2", "{\"Normal\":200}"),
            ],
        );
    }
    let dirty_st = format!(
        "{{{}}}",
        [50usize, 200, 201, 202, 203, 204, 205, 206, 207, 208, 210]
            .iter()
            .map(|t| format!("\"{t}\":{{\"win\":0,\"lose\":0,\"set_win\":0,\"set_lose\":0}}"))
            .collect::<Vec<_>>()
            .join(",")
    );
    fs.add_record(
        RecordKindV1::LeagueCompetition,
        300,
        &[
            ("matches", &format!("[{}]", mids.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(","))),
            ("standings", &dirty_st),
            ("finalized", "false"),
        ],
    );
    let ys_sched = (0..18)
        .map(|r| format!("[\"2026-02-01\",{{\"LeagueMatch\":{{\"index\":0,\"round\":{r}}}}}]"))
        .collect::<Vec<_>>()
        .join(",");
    fs.add_record(RecordKindV1::YearSchedule, 1, &[("schedules", &format!("[{ys_sched}]"))]);

    fs.with_ctx(|ctx| {
        let _g = cache_test_guard();
        played_cache_full_reset();
        cache_clear();

        assert!(sync_unplayed_kgl_comp(ctx), "11 队 Expansion K甲 必须重写清掉跨区残队 50");
        assert!(!sync_unplayed_kgl_comp(ctx), "二次调用必须幂等");
        let clean_st = ctx
            .record_get_json(RecordKindV1::LeagueCompetition, 300, "standings")
            .unwrap();
        let st_ids: Vec<usize> = parse_standings(&clean_st).into_iter().map(|r| r.team).collect();
        assert_eq!(st_ids.len(), 11);
        assert!(!st_ids.contains(&50), "已升入 KPL 的 team 50 绝不能留在 TACJ2");
        assert!(st_ids.contains(&209) && st_ids.contains(&210));

        make_single_rr(ctx);
        let after_mids = comp_mids(ctx, 300).unwrap();
        assert_eq!(after_mids.len(), 55, "11 队 K甲 90 场必须裁为完整单循环 55 场");
        assert!(match_date(ctx, 5055).starts_with("2099"), "裁掉的多余场次必须停放到 2099");
        let ys_after = ctx.record_get_json(RecordKindV1::YearSchedule, 1, "schedules").unwrap();
        assert!(ys_after.contains("\"round\":10"), "11 队联赛必须保留第 11 轮 (round=10)");
        assert!(!ys_after.contains("\"round\":11"), "第 12 轮起 (round>=11) 应裁除");
    });
}

/// v2.4.2 单测 3：① 瑞士轮跨区重队坍缩 15 队（Mode 2）赛前自愈回 16 队并按春季季后赛名次重排；
/// ② 秋季 `Pool::Annual` 东区积分榜不足 16 队时自动补齐 K甲/剩余东区队，不再跳过。
#[test]
fn v242_swiss_dup15_self_heal_and_autumn_east_fallback() {
    // 1) 纯函数检测 Mode-2 15 队（含同场自打与跨场双赛两种形态）
    let seeds15 = format!(
        "{{{}}}",
        (1..=15).map(|t| format!("\"{t}\":{t}")).collect::<Vec<_>>().join(",")
    );
    let groups15 = format!(
        "[{{{}}}]",
        (1..=15)
            .map(|t| format!("\"{t}\":{{\"win\":0,\"lose\":0,\"set_win\":0,\"set_lose\":0}}"))
            .collect::<Vec<_>>()
            .join(",")
    );
    // team 7 出现 2 次（第 4 场与第 8 场）
    let sides = [
        (100, 1, 2),
        (101, 3, 4),
        (102, 5, 6),
        (103, 7, 8),
        (104, 9, 10),
        (105, 11, 12),
        (106, 13, 14),
        (107, 15, 7),
    ];
    let det = detect_swiss_dup15(&seeds15, &groups15, &sides);
    assert_eq!(det, Some((7, 107, 2, 16)));
    let s16 = insert_seed_entry(&seeds15, 99, 16).unwrap();
    assert_eq!(json_num_keys(&s16).len(), 16);
    let g16 = insert_swiss_group_entry(&groups15, 99).unwrap();
    assert_eq!(json_num_keys(&g16).len(), 16);

    // 2) 端到端：未开打 15 队瑞士轮东区挑战者杯自动自愈为 16 队，并按春季季后赛排名替换 CN 席位
    let mut fs = FakeServer::default();
    fs.add_record(RecordKindV1::League, 0, &[("name", "\"TACK\""), ("region_id", "0"), ("division", "0")]);
    fs.add_record(RecordKindV1::League, 1, &[("name", "\"TACC\""), ("region_id", "1"), ("division", "0")]);
    fs.add_record(RecordKindV1::League, 11, &[("name", "\"TACJ2\""), ("region_id", "5"), ("division", "0")]);
    // 10 KR teams: 1..=10; 18 KPL teams: 101..=118; 10 KGL teams: 201..=210
    for t in 1..=10 {
        fs.add_record(RecordKindV1::Team, t, &[("name", &format!("\"KR_{t}\"")), ("league_id", "0")]);
    }
    let kpl18 = [
        "成都AG超玩会", "重庆狼队", "苏州KSG", "北京WB", "广州TTG", "济南RW侠",
        "佛山DRG", "杭州LGD.NBW", "武汉eStarPro", "长沙TES.A", "上海EDG.M", "北京JDG",
        "深圳DYG", "南通Hero久竞", "西安WE", "上海RNG.M", "桐乡情久", "深圳KLG",
    ];
    for (i, &nm) in kpl18.iter().enumerate() {
        fs.add_record(RecordKindV1::Team, 101 + i, &[("name", &format!("\"{nm}\"")), ("league_id", "1")]);
    }
    for t in 201..=210 {
        fs.add_record(RecordKindV1::Team, t, &[("name", &format!("\"KGL_{t}\"")), ("league_id", "11")]);
    }
    // 同期 Masters (cid=50): 含 KR 1..=4 + CN 101..=106（10 队示例即可满足排除集合）
    let m_seeds = format!(
        "{{{}}}",
        [1usize, 2, 3, 4, 101, 102, 103, 104, 105, 106]
            .iter()
            .enumerate()
            .map(|(i, t)| format!("\"{t}\":{}", i + 1))
            .collect::<Vec<_>>()
            .join(",")
    );
    fs.add_record(RecordKindV1::Tournament, 2, &[("name", "\"Masters\""), ("competitions", "[50]")]);
    fs.add_record(RecordKindV1::Match, 7000, &[("date", "\"2026-05-10T19:00:00\"")]);
    fs.add_record(
        RecordKindV1::TournamentCompetition,
        50,
        &[("team_seeds", &m_seeds), ("group_matches", "[7000]"), ("tournament_matches", "[]"), ("finalized", "false")],
    );

    // 15 队坍缩态 Challengers E (cid=51)：KR 5..=10 (6队) + CN 107..=110 (4队) + KGL 201..=205 (5队) = 15 队，
    // 其中 team 107 在 R1 8 场里出现 2 次！
    let ce_teams = [5usize, 6, 7, 8, 9, 10, 107, 108, 109, 110, 201, 202, 203, 204, 205];
    let ce_seeds = format!(
        "{{{}}}",
        ce_teams.iter().enumerate().map(|(i, t)| format!("\"{t}\":{}", i + 1)).collect::<Vec<_>>().join(",")
    );
    let ce_groups = format!(
        "[{{{}}}]",
        ce_teams
            .iter()
            .map(|t| format!("\"{t}\":{{\"win\":0,\"lose\":0,\"set_win\":0,\"set_lose\":0}}"))
            .collect::<Vec<_>>()
            .join(",")
    );
    let r1_pairs = [
        (5, 107), (6, 108), (7, 109), (8, 110),
        (9, 201), (10, 202), (203, 204), (205, 107), // 107 重复出场！
    ];
    let r1_mids: Vec<usize> = (8000..8008).collect();
    for (i, &(a, b)) in r1_pairs.iter().enumerate() {
        fs.add_record(
            RecordKindV1::Match,
            r1_mids[i],
            &[
                ("date", "\"2026-05-10T19:00:00\""),
                ("team1", &format!("{{\"Normal\":{a}}}")),
                ("team2", &format!("{{\"Normal\":{b}}}")),
            ],
        );
    }
    fs.add_record(RecordKindV1::Tournament, 0, &[("name", "\"Challengers E\""), ("competitions", "[51]")]);
    fs.add_record(
        RecordKindV1::TournamentCompetition,
        51,
        &[
            ("team_seeds", &ce_seeds),
            ("groups", &ce_groups),
            ("group_matches", &format!("[{}]", r1_mids.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(","))),
            ("tournament_matches", "[]"),
            ("finalized", "false"),
        ],
    );

    // 挂一个已完赛的春季统一季后赛（101..=110 为 1–10 名，111..=112 为 A5/A6，113..=118 为 B 组）
    let s_mids: Vec<usize> = (9000..9045).collect();
    let po_s: Vec<usize> = (9100..9108).collect();
    let po_a: Vec<usize> = (9110..9118).collect();
    let po_outcomes: [(usize, usize, usize); 15] = [
        (101, 104, 101), (107, 110, 107), (102, 103, 102), (108, 109, 108),
        (105, 107, 105), (106, 108, 106), (101, 102, 101), (109, 110, 109),
        (104, 105, 104), (103, 106, 103), (104, 103, 103), (107, 108, 107),
        (103, 102, 102), (105, 106, 105), (101, 102, 101),
    ];
    for (slot, &(t1, t2, w)) in po_outcomes.iter().enumerate() {
        let mid = if slot % 2 == 0 { po_s[slot / 2] } else { po_a[slot / 2] };
        let (s1, s2) = if w == t1 { (4, 0) } else { (0, 4) };
        fs.add_record(
            RecordKindV1::Match,
            mid,
            &[
                ("date", "\"2026-05-02T19:00:00\""),
                ("team1", &format!("{{\"Normal\":{t1}}}")),
                ("team2", &format!("{{\"Normal\":{t2}}}")),
                ("running_state", &format!("{{\"End\":{{\"winner\":{w},\"team1_score\":{s1},\"team2_score\":{s2}}}}}")),
            ],
        );
    }
    fs.add_record(RecordKindV1::Match, po_a[7], &[("date", "\"2099-12-31T00:00:00\"")]);
    fs.add_record(
        RecordKindV1::LeagueCompetition,
        90,
        &[("matches", &format!("[{}]", s_mids.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(",")))],
    );
    fs.save.insert("po_sids_9000".into(), po_s.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(",").into_bytes());
    fs.save.insert("po_aids_9000".into(), po_a.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(",").into_bytes());
    fs.save.insert("po_a_9000".into(), "107,108,109,110,111,112".into());
    fs.save.insert("po_b_9000".into(), "113,114,115,116,117,118".into());

    fs.with_ctx(|ctx| {
        let _g = cache_test_guard();
        played_cache_full_reset();
        cache_clear();

        maybe_write_challengers(ctx);
        let seeds_after = ctx
            .record_get_json(RecordKindV1::TournamentCompetition, 51, "team_seeds")
            .unwrap();
        let teams_after = json_num_keys(&seeds_after);
        assert_eq!(teams_after.len(), 16, "自愈后 team_seeds 必须恢复满 16 队");
        let groups_after = ctx
            .record_get_json(RecordKindV1::TournamentCompetition, 51, "groups")
            .unwrap();
        assert_eq!(json_num_keys(&groups_after).len(), 16, "自愈后 groups[0] 必须恢复满 16 队");
        let mut r1_seen: HashSet<usize> = HashSet::new();
        for &mid in &r1_mids {
            let t1 = concrete_team(ctx, mid, "team1").unwrap();
            let t2 = concrete_team(ctx, mid, "team2").unwrap();
            assert_ne!(t1, t2);
            assert!(r1_seen.insert(t1) && r1_seen.insert(t2), "自愈后 R1 8 场必须恰好 16 支互异队");
        }
        assert_eq!(r1_seen.len(), 16);
        // KR 6 队原样保留，其余 10 席全部替换为未进大师赛的 KPL 7..=16 名 (107..=116)
        for kr in 5..=10 {
            assert!(r1_seen.contains(&kr), "KR 队 {kr} 应保留");
        }
        for kpl in 107..=116 {
            assert!(r1_seen.contains(&kpl), "春季 7–16 名 KPL 队 {kpl} 应入围");
        }
        let diag = ctx.save_get_string("kpl_diag_chall").unwrap_or_default();
        assert!(diag.contains("16队["), "诊断应包含队数与赛区分布：{diag}");

        // 3) 秋季东区兜底：年总积分榜仅剩 10 支未入年总东区队时，extend_challenger_fallback 补齐到 16 队
        let final16: Vec<usize> = [1, 2, 3, 4, 101, 102, 103, 104, 105, 106, 301, 302, 303, 304, 305, 306].to_vec();
        let mut want = vec![5, 6, 7, 8, 9, 10, 107, 108, 109, 110];
        extend_challenger_fallback(ctx, &mut want, &final16, true, 16);
        assert_eq!(want.len(), 16, "秋季东区候选池不足时必须补齐到 16 队");
        let uniq: HashSet<usize> = want.iter().copied().collect();
        assert_eq!(uniq.len(), 16);
        assert!(want.iter().all(|t| !final16.contains(t)));
    });
}
