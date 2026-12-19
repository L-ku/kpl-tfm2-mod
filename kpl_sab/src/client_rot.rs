use crate::*;

// ================ 客户端：年总大名单页 + 5Ban 一键切换 + 首发拦截 + 转播动画 ================

#[derive(Clone, Debug, Default)]
pub(crate) struct RotPlayerSlot {
    pub(crate) aid: usize,
    pub(crate) lane: usize,
    pub(crate) ovr: i64,
    pub(crate) in_r7: bool,
    pub(crate) is_trainee: bool,
    pub(crate) name: String,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct RotTeamEntry {
    pub(crate) tid: usize,
    pub(crate) is_d8: bool,
    pub(crate) locked: bool,
    pub(crate) r7_aids: Vec<usize>,
    pub(crate) r7_names: String,
    pub(crate) badges: [String; 3],
}

#[derive(Clone, Debug, Default)]
pub(crate) struct RotBoardData {
    pub(crate) ready: bool,
    pub(crate) season_id: usize,
    pub(crate) cid: Option<usize>,
    pub(crate) my_tid: Option<usize>,
    pub(crate) my_in_16: bool,
    pub(crate) my_is_d8: bool,
    pub(crate) my_locked: bool,
    pub(crate) my_cap: usize,
    pub(crate) direct8: Vec<usize>,
    pub(crate) final16: Vec<usize>,
    pub(crate) groups: [Vec<usize>; 4],
    pub(crate) players: Vec<RotPlayerSlot>,
    pub(crate) teams: Vec<RotTeamEntry>,
}

impl RotBoardData {
    pub(crate) fn group_of(&self, tid: usize) -> Option<usize> {
        self.groups.iter().position(|g| g.contains(&tid))
    }

    pub(crate) fn team_entry(&self, tid: usize) -> Option<&RotTeamEntry> {
        self.teams.iter().find(|t| t.tid == tid)
    }
}

pub(crate) fn parse_csv_usize(s: &str) -> Vec<usize> {
    s.split(',')
        .filter_map(|x| x.trim().parse::<usize>().ok())
        .collect()
}

pub(crate) fn po_read_rot_board(ctx: &StableClient<'_>) -> RotBoardData {
    let mut d = RotBoardData {
        my_cap: ROT_MAX_SQUAD,
        ..RotBoardData::default()
    };
    let Some(raw) = ctx.save_get_string(ROT_BOARD_KEY) else {
        return d;
    };
    for (idx, line) in raw.lines().enumerate() {
        let f: Vec<&str> = line.split('\t').collect();
        if idx == 0 {
            if f.first().copied() == Some("v1") && f.get(1).copied() == Some("ready") {
                d.ready = true;
                d.season_id = f.get(2).and_then(|s| s.parse().ok()).unwrap_or(0);
                d.cid = f
                    .get(3)
                    .and_then(|s| s.parse::<i64>().ok())
                    .filter(|&v| v >= 0)
                    .map(|v| v as usize);
                d.my_tid = f.get(4).and_then(|s| s.trim().parse().ok());
                d.my_in_16 = f.get(5).copied() == Some("1");
                d.my_is_d8 = f.get(6).copied() == Some("1");
                d.my_locked = f.get(7).copied() == Some("1");
                d.my_cap = f
                    .get(8)
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(ROT_MAX_SQUAD);
            }
            continue;
        }
        match f.first().copied().unwrap_or("") {
            "D8" if f.len() >= 2 => d.direct8 = parse_csv_usize(f[1]),
            "F16" if f.len() >= 2 => d.final16 = parse_csv_usize(f[1]),
            "G" if f.len() >= 3 => {
                if let Ok(gi) = f[1].parse::<usize>() {
                    if gi < 4 {
                        d.groups[gi] = parse_csv_usize(f[2]);
                    }
                }
            }
            "P" if f.len() >= 7 => {
                if let Ok(aid) = f[1].parse::<usize>() {
                    d.players.push(RotPlayerSlot {
                        aid,
                        lane: f[2].parse().unwrap_or(0),
                        ovr: f[3].parse().unwrap_or(0),
                        in_r7: f[4] == "1",
                        is_trainee: f[5] == "1",
                        name: f[6].to_string(),
                    });
                }
            }
            "T" if f.len() >= 9 => {
                if let Ok(tid) = f[1].parse::<usize>() {
                    d.teams.push(RotTeamEntry {
                        tid,
                        is_d8: f[2] == "1",
                        locked: f[3] == "1",
                        r7_aids: parse_csv_usize(f[4]),
                        r7_names: f[5].to_string(),
                        badges: [f[6].to_string(), f[7].to_string(), f[8].to_string()],
                    });
                }
            }
            _ => {}
        }
    }
    d
}

pub(crate) fn rot_lane_cn(lane: usize) -> &'static str {
    match lane {
        0 => "对抗路",
        1 => "打野",
        2 => "中路",
        3 => "发育路",
        4 => "游走",
        _ => "位置",
    }
}

/// Home 综合赛制面板第 4 页签「年总大名单」（`page == 3`）骨架。
///
/// ⚠️ `.ui` 源码内严禁出现任何双斜杠注释，否则整棵节点树会被宿主静默拒建。
pub(crate) fn rot_page_src() -> String {
    String::from(
        r#"
#rot:empty {
  x: 16px;
  y: 80px;
  width: 1568px;
  height: 872px;
  visible: false;

  #pbox:color {
    x: 0px;
    y: 0px;
    width: 628px;
    height: 860px;
    color: #1d1f2bff;
    rounding: Uniform { rounding: 10; }
    ignore_event: true;
  }

  #ptitle:label {
    @"asset/base/style/main#bold_label";
    x: 20px;
    y: 14px;
    width: 420px;
    height: 30px;
    size: 18;
    color: #f4fffcff;
    align_x: Left;
    align_y: Center;
    text: "本队年总 7 人锁定大名单";
    ignore_event: true;
  }

  #preset:color_icon_button {
    @"asset/base/style/main#secondary_button";
    x: 454px;
    y: 13px;
    width: 154px;
    height: 32px;
    text: {
      text: "重置最优 7 人";
      font: "asset/base/font/set/bold";
      size: 13;
      align_x: Center;
      align_y: Center;
    }
  }

  #pstatus:label {
    @"asset/base/style/main#bold_label";
    x: 20px;
    y: 50px;
    width: 588px;
    height: 22px;
    size: 13;
    color: #37d5b3ff;
    align_x: Left;
    align_y: Center;
    text: "";
    ignore_event: true;
  }

  #prule:label {
    @"asset/base/style/main#label";
    x: 20px;
    y: 74px;
    width: 588px;
    height: 40px;
    size: 12;
    color: #8a93a6ff;
    align_x: Left;
    align_y: Top;
    text: "规则：年总 16 强锁 7 人名单（剔除 ≤56 分凑数青训；正式不足 7 人按实际锁 5~6 人）。首场开赛前可点击选手切换，须覆盖五路。";
    ignore_event: true;
  }

  #pmsg:label {
    @"asset/base/style/main#bold_label";
    x: 20px;
    y: 758px;
    width: 588px;
    height: 26px;
    size: 13;
    color: #ffd76aff;
    align_x: Left;
    align_y: Center;
    text: "";
    ignore_event: true;
  }

  #pfoot:label {
    @"asset/base/style/main#label";
    x: 20px;
    y: 790px;
    width: 588px;
    height: 54px;
    size: 12;
    color: #8a93a6ff;
    align_x: Left;
    align_y: Top;
    text: "首发页（Lineup）每小局开赛前可换人：16 强全程禁上名单外第 8 人；直进 8 强在小组赛每场 BO5 全员均须登场（赛点局未清零硬性拦截）。";
    ignore_event: true;
  }

  #dbox:color {
    x: 648px;
    y: 0px;
    width: 920px;
    height: 860px;
    color: #1d1f2bff;
    rounding: Uniform { rounding: 10; }
    ignore_event: true;
  }

  #dtitle:label {
    @"asset/base/style/main#bold_label";
    x: 668px;
    y: 14px;
    width: 704px;
    height: 28px;
    size: 17;
    color: #f4fffcff;
    align_x: Left;
    align_y: Center;
    text: "直进 8 强 · 年总小组赛 BO5 大师轮换追踪（每组 2 直进 + 2 资格赛 · 榜一榜二避战）";
    ignore_event: true;
  }

  #ban5_btn:color_icon_button {
    @"asset/base/style/main#secondary_button";
    x: 1384px;
    y: 12px;
    width: 164px;
    height: 32px;
    text: {
      text: "BP: 5Ban(3+2)";
      font: "asset/base/font/set/bold";
      size: 13;
      align_x: Center;
      align_y: Center;
    }
  }

  #dsub:label {
    @"asset/base/style/main#label";
    x: 668px;
    y: 46px;
    width: 880px;
    height: 22px;
    size: 12;
    color: #37d5b3ff;
    align_x: Left;
    align_y: Center;
    text: "";
    ignore_event: true;
  }

  #dcolhead:label {
    @"asset/base/style/main#label";
    x: 668px;
    y: 74px;
    width: 880px;
    height: 22px;
    size: 12;
    color: #5d6473ff;
    align_x: Left;
    align_y: Center;
    text: "分组 / 直进战队                         锁定 7 人大名单                                                 G1        G2        G3";
    ignore_event: true;
  }

  #qtitle:label {
    @"asset/base/style/main#bold_label";
    x: 668px;
    y: 636px;
    width: 880px;
    height: 24px;
    size: 15;
    color: #f4fffcff;
    align_x: Left;
    align_y: Center;
    text: "资格赛晋级 8 队 · 7 人锁定大名单（仅锁名单，无强制全员轮换）";
    ignore_event: true;
  }

  #qsummary:label {
    @"asset/base/style/main#label";
    x: 668px;
    y: 664px;
    width: 880px;
    height: 184px;
    size: 12;
    color: #c7cfdeff;
    align_x: Left;
    align_y: Top;
    text: "";
    ignore_event: true;
  }
}
"#,
    )
}

pub(crate) fn rot_player_btn_src(idx: usize) -> String {
    let y = 122 + idx * 52;
    format!(
        r#"
#pbtn{idx}:color_icon_button {{
  @"asset/base/style/main#secondary_button";
  x: 20px;
  y: {y}px;
  width: 588px;
  height: 46px;
  visible: false;
  text: {{
    text: "";
    font: "asset/base/font/set/bold";
    size: 14;
    align_x: Left;
    align_y: Center;
  }}
}}
"#
    )
}

pub(crate) fn rot_d8_row_src(idx: usize) -> String {
    let y = 100 + idx * 65;
    format!(
        r#"
#drow{idx}:empty {{
  x: 668px;
  y: {y}px;
  width: 880px;
  height: 58px;
  visible: false;

  #dbg:color {{
    width: 880px;
    height: 58px;
    color: #151722ff;
    rounding: Uniform {{ rounding: 8; }}
    ignore_event: true;
  }}

  #dgrp:label {{
    @"asset/base/style/main#bold_label";
    x: 8px;
    y: 0px;
    width: 56px;
    height: 58px;
    size: 13;
    color: #ffd76aff;
    align_x: Center;
    align_y: Center;
    text: "";
    ignore_event: true;
  }}

  #logo_slot:color {{
    x: 68px;
    anchor_y: 0.5;
    pivot_y: 0.5;
    width: 38px;
    height: 38px;
    color: #1d1f2bff;
    rounding: Uniform {{ rounding: 8; }}
    ignore_event: true;

    #logo:image {{
      width: 30px;
      height: 30px;
      anchor_x: 0.5;
      pivot_x: 0.5;
      anchor_y: 0.5;
      pivot_y: 0.5;
      ignore_event: true;
    }}
  }}

  #dname:label {{
    @"asset/base/style/main#bold_label";
    x: 114px;
    y: 6px;
    width: 176px;
    height: 24px;
    size: 14;
    color: #f4fffcff;
    align_x: Left;
    align_y: Center;
    text: "";
    ignore_event: true;
  }}

  #dlock:label {{
    @"asset/base/style/main#label";
    x: 114px;
    y: 31px;
    width: 176px;
    height: 20px;
    size: 11;
    color: #37d5b3ff;
    align_x: Left;
    align_y: Center;
    text: "";
    ignore_event: true;
  }}

  #dplayers:label {{
    @"asset/base/style/main#label";
    x: 296px;
    y: 0px;
    width: 372px;
    height: 58px;
    size: 12;
    color: #c7cfdeff;
    align_x: Left;
    align_y: Center;
    text: "";
    ignore_event: true;
  }}

  #dg0:label {{
    @"asset/base/style/main#bold_label";
    x: 674px;
    y: 13px;
    width: 62px;
    height: 32px;
    size: 13;
    color: #8a93a6ff;
    align_x: Center;
    align_y: Center;
    text: "-";
    ignore_event: true;
  }}

  #dg1:label {{
    @"asset/base/style/main#bold_label";
    x: 742px;
    y: 13px;
    width: 62px;
    height: 32px;
    size: 13;
    color: #8a93a6ff;
    align_x: Center;
    align_y: Center;
    text: "-";
    ignore_event: true;
  }}

  #dg2:label {{
    @"asset/base/style/main#bold_label";
    x: 810px;
    y: 13px;
    width: 62px;
    height: 32px;
    size: 13;
    color: #8a93a6ff;
    align_x: Center;
    align_y: Center;
    text: "-";
    ignore_event: true;
  }}
}}
"#
    )
}

pub(crate) fn po_bind_ban5_toggle(ctx: &mut StableClient<'_>, st: &Arc<Mutex<PoState>>, path: &str) {
    let last = Arc::new(AtomicU64::new(u64::MAX));
    let run = {
        let st = st.clone();
        let last = last.clone();
        move |c: &mut StableClient<'_>| {
            let f = {
                let mut s = st.lock().unwrap();
                s.events = s.events.saturating_add(1);
                s.frames
            };
            if !po_press_is_new(last.load(Ordering::SeqCst), f) {
                return;
            }
            last.store(f, Ordering::SeqCst);
            {
                let mut s = st.lock().unwrap();
                if s.rot_pending > 0 {
                    return;
                }
                s.rot_pending = 1;
                s.rot_msg = "正在切换单机 BP 禁用英雄数模式…".to_string();
                s.dirty = true;
            }
            if !c.send_command("kpl.ban5.toggle", b"1") {
                let mut s = st.lock().unwrap();
                s.rot_pending = 0;
                s.rot_msg = "发送失败（命令通道不可用）".to_string();
                s.dirty = true;
            }
        }
    };
    let r1 = run.clone();
    let _ = ctx.ui_register_click(path, "", move |c| r1(c));
    let r2 = run;
    let _ = ctx.ui_register_path_events(path, move |c| {
        if c.ui_current_event().map_or(true, |e| e.kind == Some(UiEventKindV1::Click)) {
            r2(c);
        }
    });
}

pub(crate) fn po_bind_rot_reset(ctx: &mut StableClient<'_>, st: &Arc<Mutex<PoState>>, path: &str) {
    let last = Arc::new(AtomicU64::new(u64::MAX));
    let run = {
        let st = st.clone();
        let last = last.clone();
        move |c: &mut StableClient<'_>| {
            let f = {
                let mut s = st.lock().unwrap();
                s.events = s.events.saturating_add(1);
                s.frames
            };
            if !po_press_is_new(last.load(Ordering::SeqCst), f) {
                return;
            }
            last.store(f, Ordering::SeqCst);
            {
                let mut s = st.lock().unwrap();
                if s.rot_pending > 0 {
                    return;
                }
                s.rot_pending = 1;
                s.rot_msg = "正在重置为最优 7 人大名单…".to_string();
                s.dirty = true;
            }
            if !c.send_command("kpl.roster7.reset", b"1") {
                let mut s = st.lock().unwrap();
                s.rot_pending = 0;
                s.rot_msg = "发送失败（命令通道不可用）".to_string();
                s.dirty = true;
            }
        }
    };
    let r1 = run.clone();
    let _ = ctx.ui_register_click(path, "", move |c| r1(c));
    let r2 = run;
    let _ = ctx.ui_register_path_events(path, move |c| {
        if c.ui_current_event().map_or(true, |e| e.kind == Some(UiEventKindV1::Click)) {
            r2(c);
        }
    });
}

pub(crate) fn po_bind_rot_slot(
    ctx: &mut StableClient<'_>,
    st: &Arc<Mutex<PoState>>,
    path: &str,
    slot: usize,
) {
    let last = Arc::new(AtomicU64::new(u64::MAX));
    let run = {
        let st = st.clone();
        let last = last.clone();
        move |c: &mut StableClient<'_>| {
            let f = {
                let mut s = st.lock().unwrap();
                s.events = s.events.saturating_add(1);
                s.frames
            };
            if !po_press_is_new(last.load(Ordering::SeqCst), f) {
                return;
            }
            last.store(f, Ordering::SeqCst);
            let aid = {
                let mut s = st.lock().unwrap();
                if s.rot_pending > 0 {
                    return;
                }
                let Some(&aid) = s.rot_btn_aids.get(slot) else {
                    return;
                };
                s.rot_pending = 1;
                s.rot_msg = "正在提交大名单调整…".to_string();
                s.dirty = true;
                aid
            };
            if !c.send_command("kpl.roster7.toggle", aid.to_string().as_bytes()) {
                let mut s = st.lock().unwrap();
                s.rot_pending = 0;
                s.rot_msg = "发送失败（命令通道不可用）".to_string();
                s.dirty = true;
            }
        }
    };
    let r1 = run.clone();
    let _ = ctx.ui_register_click(path, "", move |c| r1(c));
    let r2 = run;
    let _ = ctx.ui_register_path_events(path, move |c| {
        if c.ui_current_event().map_or(true, |e| e.kind == Some(UiEventKindV1::Click)) {
            r2(c);
        }
    });
}

pub(crate) fn rot_badge_color(badge: &str) -> &'static str {
    if badge.contains('✓') {
        "#37d5b3ff"
    } else if badge.contains('!') {
        "#ff6b6bff"
    } else if badge.contains('…') {
        "#ffd76aff"
    } else {
        "#8a93a6ff"
    }
}

pub(crate) fn po_redraw_rot(ctx: &mut StableClient<'_>, st: &Arc<Mutex<PoState>>) {
    let shell = format!("{PO_UI_PATH}.panel");
    let rot = format!("{shell}.rot");
    if !ctx.ui_exists(&rot) {
        return;
    }
    let ban5_off = ctx.save_get_string(BAN5_MODE_KEY).as_deref() == Some("off");
    let ban5_btn = format!("{rot}.ban5_btn");
    if ctx.ui_exists(&ban5_btn) {
        let _ = ctx.ui_set_visible(&ban5_btn, true);
        if ban5_off {
            let _ = ctx.ui_set_text(&ban5_btn, "BP: 原版3Ban");
            let _ = ctx.ui_set_properties(
                &ban5_btn,
                "btn: { color: #2a2f3dff; } text: { color: #a8b2c4ff; }",
            );
        } else {
            let _ = ctx.ui_set_text(&ban5_btn, "BP: 5Ban(3+2)");
            let _ = ctx.ui_set_properties(
                &ban5_btn,
                "btn: { color: #173b36ff; } text: { color: #37d5b3ff; }",
            );
        }
    }
    let data = po_read_rot_board(ctx);
    let grp_names = ["A组", "B组", "C组", "D组"];

    if !data.ready {
        let _ = ctx.ui_set_visible(&format!("{rot}.preset"), false);
        let _ = ctx.ui_set_text(
            &format!("{rot}.pstatus"),
            "状态：本届年总 16 强尚未定稿（夏季总决赛 + 年总资格赛 & 突围赛打完后开启）",
        );
        let _ = ctx.ui_set_properties(&format!("{rot}.pstatus"), "color: #8a93a6ff;");
        let msg_now = st.lock().unwrap().rot_msg.clone();
        let _ = ctx.ui_set_text(&format!("{rot}.pmsg"), &msg_now);
        {
            let mut s = st.lock().unwrap();
            s.rot_btn_aids.clear();
        }
        for i in 0..ROT_PLAYER_SLOTS {
            let p = format!("{rot}.pbtn{i}");
            if ctx.ui_exists(&p) {
                let _ = ctx.ui_set_visible(&p, false);
            }
        }
        let _ = ctx.ui_set_text(
            &format!("{rot}.dsub"),
            "等待年总 16 强名单出炉后展示分组、7 人大名单及小组赛 BO5 大师轮换进度。",
        );
        for i in 0..ROT_D8_SLOTS {
            let p = format!("{rot}.drow{i}");
            if ctx.ui_exists(&p) {
                let _ = ctx.ui_set_visible(&p, false);
            }
        }
        let _ = ctx.ui_set_text(&format!("{rot}.qsummary"), "暂无数据。");
        return;
    }

    // 左栏：本队 7 人大名单交互。
    let selected_n = data.players.iter().filter(|p| p.in_r7).count();
    if !data.my_in_16 {
        let _ = ctx.ui_set_visible(&format!("{rot}.preset"), false);
        let _ = ctx.ui_set_text(
            &format!("{rot}.pstatus"),
            "本队未能晋级本届年总 16 强（可在右栏查看各晋级队大名单与轮换追踪）",
        );
        let _ = ctx.ui_set_properties(&format!("{rot}.pstatus"), "color: #8a93a6ff;");
    } else {
        let _ = ctx.ui_set_visible(&format!("{rot}.preset"), !data.my_locked);
        let tier_txt = if data.my_is_d8 {
            "直进 8 强（小组赛 BO5 须全员轮换）"
        } else {
            "资格赛晋级（仅锁 7 人名单，无强制轮换）"
        };
        let lock_txt = if data.my_locked {
            format!("🔒 已永久锁定（{selected_n}/{} 人） · {tier_txt}", data.my_cap)
        } else {
            format!("✎ 赛前可微调（已选 {selected_n}/{} 人） · {tier_txt}", data.my_cap)
        };
        let _ = ctx.ui_set_text(&format!("{rot}.pstatus"), &lock_txt);
        let col = if data.my_locked { "#ffd76aff" } else { "#37d5b3ff" };
        let _ = ctx.ui_set_properties(&format!("{rot}.pstatus"), &format!("color: {col};"));
    }

    {
        let aids: Vec<usize> = data.players.iter().take(ROT_PLAYER_SLOTS).map(|p| p.aid).collect();
        let mut s = st.lock().unwrap();
        if s.rot_btn_aids != aids {
            s.rot_btn_aids = aids;
        }
    }
    for i in 0..ROT_PLAYER_SLOTS {
        let path = format!("{rot}.pbtn{i}");
        if !ctx.ui_exists(&path) {
            continue;
        }
        let Some(p) = data.players.get(i).filter(|_| data.my_in_16) else {
            let _ = ctx.ui_set_visible(&path, false);
            continue;
        };
        let _ = ctx.ui_set_visible(&path, true);
        let tag = if p.in_r7 {
            "  [✓ 已锁入年总名单]"
        } else if p.is_trainee {
            "  [凑数青训 · 排除]"
        } else {
            "  [    未入选    ]"
        };
        let label = format!(
            "{tag}   {:<4} · {}   （能力 {}）",
            rot_lane_cn(p.lane),
            p.name,
            p.ovr
        );
        let _ = ctx.ui_set_text(&path, &label);
        let style = if p.in_r7 && !data.my_locked {
            "disable: false; btn: { color: #14493fff; } text: { color: #f4fffcff; }"
        } else if p.in_r7 {
            "disable: true; btn: { color: #1a3735ff; } text: { color: #bfece2ff; }"
        } else if p.is_trainee || data.my_locked {
            "disable: true; btn: { color: #171923ff; } text: { color: #5f6677ff; }"
        } else {
            "disable: false; btn: { color: #262a3aff; } text: { color: #c7cfdeff; }"
        };
        let _ = ctx.ui_set_properties(&path, style);
    }

    let msg = st.lock().unwrap().rot_msg.clone();
    let msg_line = if !msg.is_empty() {
        msg
    } else if data.my_in_16 && !data.my_locked {
        "点击上方选手即可移出/加入 7 人名单；首场年总比赛开赛后永久锁定。".to_string()
    } else if data.my_in_16 {
        "本队首场年总已开打，7 人大名单已永久锁定。".to_string()
    } else {
        String::new()
    };
    let _ = ctx.ui_set_text(&format!("{rot}.pmsg"), &msg_line);

    // 右栏顶部：4 个小组种子分组概览（验证每组 2 直进 + 2 资格赛、榜一榜二异组）。
    let has_groups = data.groups.iter().all(|g| !g.is_empty());
    let g_line = if has_groups {
        let mut parts = Vec::with_capacity(4);
        for gi in 0..4 {
            let names: Vec<String> = data.groups[gi]
                .iter()
                .map(|&t| {
                    let star = if data.direct8.first() == Some(&t) {
                        "①"
                    } else if data.direct8.get(1) == Some(&t) {
                        "②"
                    } else if data.direct8.contains(&t) {
                        "★"
                    } else {
                        ""
                    };
                    let n = ctx.team_name(t).unwrap_or_else(|| format!("#{t}"));
                    format!("{star}{n}")
                })
                .collect();
            parts.push(format!("{}: {}", grp_names[gi], names.join("/")));
        }
        parts.join("  ｜  ")
    } else {
        "年总杯赛分组尚未抽签（12 月初抽签时自动保障每组 2 直进 + 2 资格赛、榜①榜②不同组）"
            .to_string()
    };
    let _ = ctx.ui_set_text(&format!("{rot}.dsub"), &g_line);

    // 右栏主体：直进 8 强行。
    for i in 0..ROT_D8_SLOTS {
        let row_path = format!("{rot}.drow{i}");
        if !ctx.ui_exists(&format!("{row_path}.dname")) {
            continue;
        }
        let Some(&tid) = data.direct8.get(i) else {
            let _ = ctx.ui_set_visible(&row_path, false);
            continue;
        };
        let _ = ctx.ui_set_visible(&row_path, true);
        let grp_label = match data.group_of(tid) {
            Some(gi) => format!("{}\n#{}", grp_names[gi], i + 1),
            None => format!("直#{ }", i + 1).replace(' ', ""),
        };
        let _ = ctx.ui_set_text(&format!("{row_path}.dgrp"), &grp_label);
        let tname = ctx.team_name(tid).unwrap_or_else(|| format!("#{tid}"));
        let _ = ctx.ui_set_text(&format!("{row_path}.dname"), &tname);
        if let Some(logo) = ctx.record_get_string(RecordKindV1::Team, tid, "logo") {
            let lp = format!("{row_path}.logo_slot.logo");
            let _ = ctx.ui_set_team_logo(&lp, &logo);
            let _ = ctx.ui_set_visible(&lp, true);
        } else {
            let _ = ctx.ui_set_visible(&format!("{row_path}.logo_slot.logo"), false);
        }
        if let Some(te) = data.team_entry(tid) {
            let ltxt = if te.locked {
                format!("🔒 已锁 {} 人", te.r7_aids.len())
            } else {
                format!("预填 {} 人（待开赛锁）", te.r7_aids.len())
            };
            let _ = ctx.ui_set_text(&format!("{row_path}.dlock"), &ltxt);
            let _ = ctx.ui_set_text(&format!("{row_path}.dplayers"), &te.r7_names);
            for bi in 0..3 {
                let bp = format!("{row_path}.dg{bi}");
                let _ = ctx.ui_set_text(&bp, &te.badges[bi]);
                let _ = ctx.ui_set_properties(
                    &bp,
                    &format!("color: {};", rot_badge_color(&te.badges[bi])),
                );
            }
        }
    }

    // 右栏底部：资格赛晋级 8 队的 7 人名单紧凑汇总。
    let mut qlines: Vec<String> = Vec::new();
    for &tid in data.final16.iter().skip(DIRECT_RANK_HI) {
        let g = data
            .group_of(tid)
            .map(|gi| grp_names[gi])
            .unwrap_or("待抽");
        let tname = ctx.team_name(tid).unwrap_or_else(|| format!("#{tid}"));
        if let Some(te) = data.team_entry(tid).filter(|te| !te.is_d8) {
            let lk = if te.locked { "已锁" } else { "预填" };
            qlines.push(format!("[{g}·{lk}] {tname}：{}", te.r7_names));
        } else {
            qlines.push(format!("[{g}] {tname}"));
        }
    }
    let _ = ctx.ui_set_text(&format!("{rot}.qsummary"), &qlines.join("\n"));
}

// ---------------- 比赛首发页（Lineup）7 人锁定 & 赛点大师轮换硬性门禁 ----------------

#[derive(Clone, Debug)]
pub(crate) struct LineupGateInput {
    pub(crate) roster7: Vec<usize>,
    pub(crate) is_direct8: bool,
    pub(crate) is_group: bool,
    pub(crate) need_win: i64,
    pub(crate) my_wins: i64,
    pub(crate) opp_wins: i64,
    pub(crate) played_before: HashSet<usize>,
    pub(crate) selected: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LineupGateVerdict {
    pub(crate) block_submit: bool,
    pub(crate) outside_r7: Vec<usize>,
    pub(crate) unplayed_before: Vec<usize>,
    pub(crate) still_unplayed_after: Vec<usize>,
    pub(crate) min_sets_left: i64,
    pub(crate) covered_after: usize,
}

/// 纯函数判定首发页提交门禁（由单测全覆盖验证）：
///   1. 全部 16 支年总队（小组赛 + 淘汰赛）：只要选中的首发里含有 `roster7` 之外的选手，直接拦截。
///   2. 直进 8 强的小组赛 BO5（`is_direct8 && is_group`）：设 `min_sets_left = max(1, need_win - max(my_wins, opp_wins))`，
///      本局打完后至多只保证还剩 `min_sets_left - 1` 局（每局最多上 5 人）；
///      若 `still_unplayed_after.len() > (min_sets_left - 1) * 5`（特别地，赛点局 `min_sets_left == 1` 时
///      `still_unplayed_after` 非空），硬性拦截提交！
pub(crate) fn eval_lineup_gate(inp: &LineupGateInput) -> LineupGateVerdict {
    let r7_set: HashSet<usize> = inp.roster7.iter().copied().collect();
    let sel_set: HashSet<usize> = inp.selected.iter().copied().collect();
    let outside_r7: Vec<usize> = inp
        .selected
        .iter()
        .copied()
        .filter(|id| !r7_set.contains(id))
        .collect();
    let unplayed_before: Vec<usize> = inp
        .roster7
        .iter()
        .copied()
        .filter(|id| !inp.played_before.contains(id))
        .collect();
    let still_unplayed_after: Vec<usize> = unplayed_before
        .iter()
        .copied()
        .filter(|id| !sel_set.contains(id))
        .collect();
    let covered_after = inp.roster7.len().saturating_sub(still_unplayed_after.len());
    let max_w = inp.my_wins.max(inp.opp_wins);
    let min_sets_left = (inp.need_win - max_w).max(1);
    let max_future_slots = ((min_sets_left - 1).max(0) as usize) * 5;
    let rot_violation =
        inp.is_direct8 && inp.is_group && still_unplayed_after.len() > max_future_slots;
    let block_submit = !outside_r7.is_empty() || rot_violation;
    LineupGateVerdict {
        block_submit,
        outside_r7,
        unplayed_before,
        still_unplayed_after,
        min_sets_left,
        covered_after,
    }
}

pub(crate) const LINEUP_WARN_SRC: &str = r#"
#kpl_warn:label {
  @"asset/base/style/main#bold_label";
  anchor_x: 1;
  pivot_x: 1;
  x: -206px;
  anchor_y: 0.5;
  pivot_y: 0.5;
  width: 620px;
  height: 44px;
  size: 13;
  color: #ff7b7bff;
  align_x: Right;
  align_y: Center;
  text: "";
  visible: false;
  ignore_event: true;
}
"#;

pub(crate) const LINEUP_LOCK_BTN_SRC: &str = r#"
#kpl_reg_lock:color_icon_button {
  @"asset/base/style/main#secondary_button";
  anchor_x: 1;
  pivot_x: 1;
  x: -12px;
  anchor_y: 0.5;
  pivot_y: 0.5;
  width: 184px;
  height: 46px;
  disable: true;
  visible: false;
  btn: {
    color: #4a1c24ff;
  }
  text: {
    text: "需完成轮换要求";
    font: "asset/base/font/set/bold";
    size: 15;
    color: #ffd7d7ff;
    align_x: Center;
    align_y: Center;
  }
}
"#;

pub(crate) fn client_match_get_json(ctx: &StableClient<'_>, mid: usize, path: &str) -> Option<String> {
    ctx.record_get_json(RecordKindV1::Match, mid, path)
        .or_else(|| ctx.record_get_json(RecordKindV1::MatchNormal, mid, path))
}

pub(crate) fn client_match_normal_pair(ctx: &StableClient<'_>, mid: usize) -> (Option<usize>, Option<usize>) {
    let parse_side = |field: &str| -> Option<usize> {
        let raw = client_match_get_json(ctx, mid, field)?;
        let key = "\"Normal\":";
        let pos = raw.find(key)?;
        let rest = raw[pos + key.len()..].trim_start();
        let end = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        rest[..end].parse().ok()
    };
    (parse_side("team1"), parse_side("team2"))
}

/// 读取客户端可见的一场 `Match` 已完成小局比分与 `tid` 已登场选手集合，以及各局 `tid` 的 5 人阵容历史。
pub(crate) fn client_match_series_state(
    ctx: &StableClient<'_>,
    mid: usize,
    tid: usize,
) -> (i64, i64, HashSet<usize>, Vec<Vec<usize>>) {
    let mut my_w = 0i64;
    let mut opp_w = 0i64;
    let mut played = HashSet::new();
    let mut history: Vec<Vec<usize>> = Vec::new();
    let Some(rj) = client_match_get_json(ctx, mid, "replays") else {
        return (0, 0, played, history);
    };
    for rid in parse_ids(&rj) {
        let blue_tid = ctx
            .record_get_json(RecordKindV1::MatchReplay, rid, "blue_team_id")
            .and_then(|s| s.trim().parse::<usize>().ok());
        let red_tid = ctx
            .record_get_json(RecordKindV1::MatchReplay, rid, "red_team_id")
            .and_then(|s| s.trim().parse::<usize>().ok());
        let blue_win = ctx
            .record_get_json(RecordKindV1::MatchReplay, rid, "blue_team_win")
            .as_deref()
            == Some("true");
        let field = if blue_tid == Some(tid) {
            if blue_win {
                my_w += 1;
            } else {
                opp_w += 1;
            }
            "blue_team"
        } else if red_tid == Some(tid) {
            if blue_win {
                opp_w += 1;
            } else {
                my_w += 1;
            }
            "red_team"
        } else {
            continue;
        };
        if let Some(arr) = ctx.record_get_json(RecordKindV1::MatchReplay, rid, field) {
            let set_aids = parse_replay_athlete_ids(&arr);
            for &aid in &set_aids {
                played.insert(aid);
            }
            if !set_aids.is_empty() {
                history.push(set_aids);
            }
        }
    }
    (my_w, opp_w, played, history)
}

/// 取某支队伍的一队在约选手 `(aid, name)`，按名字长度降序排列以免短名误命中长名子串。
pub(crate) fn client_team_athlete_names(ctx: &StableClient<'_>, tid: usize) -> Vec<(usize, String)> {
    let needle = format!("\"team_id\":{tid}");
    let needle_sp = format!("\"team_id\": {tid}");
    let mut out = Vec::new();
    for aid in ctx.athlete_ids() {
        let c = ctx
            .record_get_json(RecordKindV1::Athlete, aid, "contract")
            .unwrap_or_default();
        if !c.contains("InContract") || (!c.contains(&needle) && !c.contains(&needle_sp)) {
            continue;
        }
        let Some(name) = ctx
            .athlete_name(aid)
            .or_else(|| ctx.record_get_string(RecordKindV1::Athlete, aid, "name"))
        else {
            continue;
        };
        if !name.trim().is_empty() {
            out.push((aid, name));
        }
    }
    out.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));
    out
}

pub(crate) fn resolve_name_to_aid(raw_text: &str, roster: &[(usize, String)]) -> Option<usize> {
    let t = raw_text.trim();
    if t.is_empty() {
        return None;
    }
    if let Some(&(aid, _)) = roster.iter().find(|(_, n)| n.trim() == t) {
        return Some(aid);
    }
    roster
        .iter()
        .find(|(_, n)| !n.trim().is_empty() && t.contains(n.trim()))
        .map(|&(aid, _)| aid)
}

/// 定位当前活跃的年总 `Champions` 容器 ID（优先用服务端 `kpl_rot_board` 指定的 `cid`，兜底扫描客户端表）。
pub(crate) fn client_active_champions_cid(ctx: &StableClient<'_>, board: &RotBoardData) -> Option<usize> {
    if let Some(cid) = board.cid {
        if ctx
            .record_get_json(RecordKindV1::TournamentCompetition, cid, "groups")
            .is_some()
        {
            return Some(cid);
        }
    }
    for cid in ctx.record_ids(RecordKindV1::TournamentCompetition) {
        if ctx
            .record_get_json(RecordKindV1::TournamentCompetition, cid, "finalized")
            .as_deref()
            == Some("true")
        {
            continue;
        }
        let Some(tid) = ctx
            .record_get_i64(RecordKindV1::TournamentCompetition, cid, "tournament_id")
            .map(|x| x as usize)
        else {
            continue;
        };
        let kind = ctx
            .record_get_json(RecordKindV1::Tournament, tid, "kind")
            .unwrap_or_default();
        if kind.contains("Champions") {
            return Some(cid);
        }
    }
    None
}

/// 在 `Lineup` 场景找到玩家队伍当前正在选首发的年总比赛 `(mid, is_group, need_win)`。
pub(crate) fn client_find_player_lineup_match(
    ctx: &StableClient<'_>,
    cid: usize,
    my_tid: usize,
) -> Option<(usize, bool, i64)> {
    let today = ctx
        .game_date()
        .map(|(y, m, d)| format!("{y:04}-{m:02}-{d:02}"))
        .unwrap_or_default();
    let mut cands: Vec<(usize, bool, i64, i32, String)> = Vec::new();
    for (field, is_group, def_nw) in [
        ("group_matches", true, 3i64),
        ("tournament_matches", false, 4i64),
    ] {
        let Some(mj) = ctx.record_get_json(RecordKindV1::TournamentCompetition, cid, field) else {
            continue;
        };
        for mid in parse_ids(&mj) {
            let date = client_match_get_json(ctx, mid, "date")
                .map(|s| s.trim_matches('"').to_string())
                .unwrap_or_default();
            if date.starts_with("2099") {
                continue;
            }
            let (a, b) = client_match_normal_pair(ctx, mid);
            if a != Some(my_tid) && b != Some(my_tid) {
                continue;
            }
            let rs = client_match_get_json(ctx, mid, "running_state").unwrap_or_default();
            if rs.contains("Done") {
                continue;
            }
            let nw = client_match_get_json(ctx, mid, "need_win")
                .and_then(|s| s.trim().parse::<i64>().ok())
                .unwrap_or(def_nw);
            let prio = if rs.contains("SelectLineup") {
                0
            } else if !today.is_empty() && date.starts_with(&today) {
                1
            } else {
                continue;
            };
            cands.push((mid, is_group, nw, prio, date));
        }
    }
    cands.sort_by(|a, b| a.3.cmp(&b.3).then_with(|| a.4.cmp(&b.4)));
    cands.first().map(|&(m, g, nw, _, _)| (m, g, nw))
}

/// 带赛季失效的客户端队伍选手名缓存：首次命中后后续渲染帧 **0 次 Athlete FFI 调用**。
pub(crate) fn client_team_athlete_names_cached(
    ctx: &StableClient<'_>,
    st: &Arc<Mutex<PoState>>,
    board: &RotBoardData,
    tid: usize,
) -> Vec<(usize, String)> {
    {
        let mut s = st.lock().unwrap();
        if board.season_id != 0 && s.client_rosters_season != board.season_id {
            s.client_rosters.clear();
            s.client_rosters_season = board.season_id;
        }
        if let Some(cached) = s.client_rosters.get(&tid) {
            return cached.clone();
        }
    }
    let built = client_team_athlete_names(ctx, tid);
    if !built.is_empty() {
        st.lock().unwrap().client_rosters.insert(tid, built.clone());
    }
    built
}

/// 读取 `Lineup` 界面 `selected.list.athlete0..4` 当前选中的 5 名首发选手 `athlete_id`。
pub(crate) fn client_read_lineup_selected(
    ctx: &StableClient<'_>,
    st: &Arc<Mutex<PoState>>,
    board: &RotBoardData,
    my_tid: usize,
) -> Vec<usize> {
    let list_base = if ctx.ui_exists("main.selected.list") {
        "main.selected.list"
    } else if ctx.ui_exists("selected.list") {
        "selected.list"
    } else {
        return Vec::new();
    };
    let roster = client_team_athlete_names_cached(ctx, st, board, my_tid);
    if roster.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(5);
    for i in 0..5 {
        let slot = format!("{list_base}.athlete{i}");
        let mut found = ctx
            .ui_text(&format!("{slot}.text"))
            .and_then(|t| resolve_name_to_aid(&t, &roster))
            .or_else(|| {
                ctx.ui_text(&format!("{slot}.name"))
                    .and_then(|t| resolve_name_to_aid(&t, &roster))
            })
            .or_else(|| ctx.ui_text(&slot).and_then(|t| resolve_name_to_aid(&t, &roster)));
        if found.is_none() {
            for kid in ctx.ui_child_names(&slot) {
                let kp = format!("{slot}.{kid}");
                if let Some(aid) = ctx.ui_text(&kp).and_then(|t| resolve_name_to_aid(&t, &roster)) {
                    found = Some(aid);
                    break;
                }
            }
        }
        if let Some(aid) = found {
            if !out.contains(&aid) {
                out.push(aid);
            }
        }
    }
    out
}

pub(crate) fn client_athlete_name(ctx: &StableClient<'_>, aid: usize) -> String {
    ctx.athlete_name(aid)
        .or_else(|| ctx.record_get_string(RecordKindV1::Athlete, aid, "name"))
        .unwrap_or_else(|| format!("#{aid}"))
}

pub(crate) fn po_tick_lineup(ctx: &mut StableClient<'_>, st: &Arc<Mutex<PoState>>, allow_pulse: bool) {
    let state_base = if ctx.ui_exists("main.selected.state") {
        "main.selected.state"
    } else if ctx.ui_exists("selected.state") {
        "selected.state"
    } else {
        return;
    };
    let reg_path = format!("{state_base}.register");
    let coach_path = format!("{state_base}.to_coach");
    let warn_path = format!("{state_base}.kpl_warn");
    let lock_path = format!("{state_base}.kpl_reg_lock");

    let board = po_read_rot_board(ctx);
    let Some(my_tid) = ctx.player_team_id() else {
        return;
    };
    let active_match = if board.ready && board.my_in_16 {
        client_active_champions_cid(ctx, &board)
            .and_then(|cid| client_find_player_lineup_match(ctx, cid, my_tid))
    } else {
        None
    };

    let Some((mid, is_group, need_win)) = active_match else {
        // 非年总比赛：绝不触碰原版按钮，若自定义节点存在则隐藏。
        if ctx.ui_exists(&warn_path) {
            let _ = ctx.ui_set_visible(&warn_path, false);
        }
        if ctx.ui_exists(&lock_path) {
            let _ = ctx.ui_set_visible(&lock_path, false);
        }
        return;
    };

    let Some(te) = board.team_entry(my_tid) else {
        return;
    };
    if te.r7_aids.is_empty() {
        return;
    }

    if !ctx.ui_exists(&warn_path) {
        let _ = po_spawn_tree(ctx, state_base, LINEUP_WARN_SRC);
    }
    if !ctx.ui_exists(&lock_path) {
        let _ = po_spawn_tree(ctx, state_base, LINEUP_LOCK_BTN_SRC);
    }
    // 年总期间隐藏“交给教练自动提交”，确保每次提交都经过 7 人名单与赛点轮换门禁。
    if ctx.ui_exists(&coach_path) {
        let _ = ctx.ui_set_visible(&coach_path, false);
    }

    let (my_wins, opp_wins, played_before, history) = client_match_series_state(ctx, mid, my_tid);
    let set_no = history.len() + 1;
    let selected = client_read_lineup_selected(ctx, st, &board, my_tid);
    if selected.is_empty() {
        return;
    }

    let inp = LineupGateInput {
        roster7: te.r7_aids.clone(),
        is_direct8: board.my_is_d8,
        is_group,
        need_win,
        my_wins,
        opp_wins,
        played_before: played_before.clone(),
        selected: selected.clone(),
    };
    let verdict = eval_lineup_gate(&inp);

    // 标题栏进度条：实时提示已登场人数与待登场选手。
    let header_path = if ctx.ui_exists("main.header") {
        Some("main.header")
    } else if ctx.ui_exists("header") {
        Some("header")
    } else {
        None
    };
    if let Some(hp) = header_path {
        let total = te.r7_aids.len();
        let htxt = if board.my_is_d8 && is_group {
            if verdict.still_unplayed_after.is_empty() {
                format!(
                    "选手首发  ｜  【KPL大师轮换 · 第{set_no}局】✓ 本局阵容已集齐全部 {total}/{total} 人登场要求"
                )
            } else {
                let rem_names: Vec<String> = verdict
                    .still_unplayed_after
                    .iter()
                    .map(|&a| client_athlete_name(ctx, a))
                    .collect();
                let mp_tag = if verdict.min_sets_left <= 1 {
                    " · ⚠赛点局须全部排入首发"
                } else {
                    ""
                };
                format!(
                    "选手首发  ｜  【KPL大师轮换 · 第{set_no}局】覆盖 {}/{total} · 待登场：{}{mp_tag}",
                    verdict.covered_after,
                    rem_names.join("、")
                )
            }
        } else {
            format!("选手首发  ｜  【年总 {total} 人锁定大名单 · 第{set_no}局】限锁定名单内选手登场")
        };
        let _ = ctx.ui_set_text(hp, &htxt);
    }

    if verdict.block_submit {
        if ctx.ui_exists(&reg_path) {
            let _ = ctx.ui_set_visible(&reg_path, false);
        }
        if ctx.ui_exists(&lock_path) {
            let btn_txt = if !verdict.outside_r7.is_empty() {
                "非年总7人名单"
            } else {
                "赛点须完成轮换"
            };
            let _ = ctx.ui_set_text(&lock_path, btn_txt);
            let _ = ctx.ui_set_visible(&lock_path, true);
        }
        if ctx.ui_exists(&warn_path) {
            let wtxt = if !verdict.outside_r7.is_empty() {
                let bad: Vec<String> = verdict
                    .outside_r7
                    .iter()
                    .map(|&a| client_athlete_name(ctx, a))
                    .collect();
                format!(
                    "⚠ 非年总锁定名单选手不可上场：{}（请换回锁定 {} 人内成员）",
                    bad.join("、"),
                    te.r7_aids.len()
                )
            } else {
                let need: Vec<String> = verdict
                    .still_unplayed_after
                    .iter()
                    .map(|&a| client_athlete_name(ctx, a))
                    .collect();
                format!(
                    "⚠ 大师轮换赛点强制：当前比分 {my_wins}-{opp_wins}，本局必须排入未登场选手：{}",
                    need.join("、")
                )
            };
            let _ = ctx.ui_set_properties(&warn_path, "color: #ff7b7bff;");
            let _ = ctx.ui_set_text(&warn_path, &wtxt);
            let _ = ctx.ui_set_visible(&warn_path, true);
        }
    } else {
        if ctx.ui_exists(&lock_path) {
            let _ = ctx.ui_set_visible(&lock_path, false);
        }
        if ctx.ui_exists(&reg_path) {
            let _ = ctx.ui_set_visible(&reg_path, true);
        }
        if ctx.ui_exists(&warn_path) {
            if board.my_is_d8 && is_group {
                let itxt = if verdict.still_unplayed_after.is_empty() {
                    format!(
                        "✓ 大师轮换达标：本局后全员 {}/{} 人均已登场",
                        te.r7_aids.len(),
                        te.r7_aids.len()
                    )
                } else {
                    let rem: Vec<String> = verdict
                        .still_unplayed_after
                        .iter()
                        .map(|&a| client_athlete_name(ctx, a))
                        .collect();
                    format!(
                        "大师轮换：本局后已覆盖 {}/{}（待登场：{}，赛点前排入即可）",
                        verdict.covered_after,
                        te.r7_aids.len(),
                        rem.join("、")
                    )
                };
                let _ = ctx.ui_set_properties(&warn_path, "color: #37d5b3ff;");
                let _ = ctx.ui_set_text(&warn_path, &itxt);
                let _ = ctx.ui_set_visible(&warn_path, true);
            } else {
                let _ = ctx.ui_set_visible(&warn_path, false);
            }
        }
    }

    // 排入待登场替补即时反馈（0.9s 青金扫光 + 灯珠脉冲 + 轻提示音）。
    if allow_pulse && board.my_is_d8 && is_group && selected.len() == 5 {
        let cur_rem = verdict.still_unplayed_after.len();
        let key = (mid, history.len());
        let anchor_rect = ctx
            .ui_node_rect("main.selected")
            .or_else(|| ctx.ui_node_rect("selected"));
        let sel_set_now: HashSet<usize> = selected.iter().copied().collect();
        let debut_names_now: Vec<String> = verdict
            .unplayed_before
            .iter()
            .copied()
            .filter(|id| sel_set_now.contains(id))
            .map(|a| client_athlete_name(ctx, a))
            .collect();
        let mut trigger_sfx = false;
        {
            let mut s = st.lock().unwrap();
            if s.lineup_last_match != Some(key) {
                s.lineup_last_match = Some(key);
                s.lineup_prev_rem = Some(cur_rem);
            } else if let Some(prev_rem) = s.lineup_prev_rem {
                if cur_rem < prev_rem {
                    let dot_states: Vec<u8> = te
                        .r7_aids
                        .iter()
                        .map(|id| {
                            if played_before.contains(id) {
                                1
                            } else if sel_set_now.contains(id) {
                                2
                            } else {
                                0
                            }
                        })
                        .collect();
                    s.lineup_pulse = Some(LineupPulseAnim {
                        elapsed_us: 0,
                        dot_states,
                        debut_name: debut_names_now.join("、"),
                        anchor_rect,
                    });
                    trigger_sfx = true;
                }
                s.lineup_prev_rem = Some(cur_rem);
            } else {
                s.lineup_prev_rem = Some(cur_rem);
            }
        }
        if trigger_sfx {
            let _ = ctx.play_sound("asset/base/sound/sfx/chat_notification", 0.55);
        }
    }
}

pub(crate) const LINEUP_PULSE_DUR_US: u64 = 900_000;

pub(crate) fn po_advance_lineup_pulse(st: &Arc<Mutex<PoState>>, dt_micros: u64) {
    let step = dt_micros.min(100_000);
    let mut s = st.lock().unwrap();
    if let Some(ref mut p) = s.lineup_pulse {
        p.elapsed_us = p.elapsed_us.saturating_add(step);
        if p.elapsed_us >= LINEUP_PULSE_DUR_US {
            s.lineup_pulse = None;
        }
    }
}

// ---------------- BP 界面大师轮换检测 + KPL 转播级矢量动画 ----------------

pub(crate) static DRAFT_OBS: OnceLock<Mutex<HashMap<usize, Vec<usize>>>> = OnceLock::new();

pub(crate) fn draft_obs_map() -> &'static Mutex<HashMap<usize, Vec<usize>>> {
    DRAFT_OBS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(crate) fn record_draft_lineups(ctx: &StableDraftContext<'_>) {
    let mut g = draft_obs_map().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(t) = ctx.ally_team() {
        let a = ctx.ally_athletes();
        if a.len() == 5 {
            g.insert(t, a.to_vec());
        }
    }
    if let Some(t) = ctx.enemy_team() {
        let e = ctx.enemy_athletes();
        if e.len() == 5 {
            g.insert(t, e.to_vec());
        }
    }
}

/// 零干扰 BP 阵容观察器：只把引擎传入的双方本局 5 名登场选手 ID 记入缓存，所有评分一律 `Pass`。
pub(crate) struct RotDraftObserver;

impl StableDraftHook for RotDraftObserver {
    fn id(&self) -> String {
        "kpl_sab_rot_observer".to_string()
    }

    fn score_ban(
        &self,
        ctx: &StableDraftContext<'_>,
        _candidate: usize,
        _base_score: f32,
    ) -> StableDraftDecision {
        record_draft_lineups(ctx);
        StableDraftDecision::Pass
    }

    fn score_pick(
        &self,
        ctx: &StableDraftContext<'_>,
        _candidate: usize,
        _base_score: f32,
    ) -> StableDraftDecision {
        record_draft_lineups(ctx);
        StableDraftDecision::Pass
    }
}

/// 纯函数：比对上一局 5 人与本局 5 人阵容，输出换人对调明细 `(out_aid, in_aid, is_debut)` 与 7 人灯珠状态。
///
/// 灯珠状态：`0` = 尚未登场，`1` = 此前已登场（或本局登场但非新点亮），`2` = 本局首次登场（脉冲点亮！）。
pub(crate) fn detect_rotation_swaps(
    prev_lineup: &[usize],
    cur_lineup: &[usize],
    r7: &[usize],
    played_before: &HashSet<usize>,
) -> (Vec<(usize, usize, bool)>, Vec<u8>) {
    if prev_lineup.len() < 5 || cur_lineup.len() < 5 {
        return (Vec::new(), Vec::new());
    }
    let prev_set: HashSet<usize> = prev_lineup.iter().copied().collect();
    let cur_set: HashSet<usize> = cur_lineup.iter().copied().collect();
    let outs: Vec<usize> = prev_lineup
        .iter()
        .copied()
        .filter(|id| !cur_set.contains(id))
        .collect();
    let ins: Vec<usize> = cur_lineup
        .iter()
        .copied()
        .filter(|id| !prev_set.contains(id))
        .collect();
    if outs.is_empty() || ins.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let r7_set: HashSet<usize> = r7.iter().copied().collect();
    let pairs_n = outs.len().min(ins.len());
    let mut swaps = Vec::with_capacity(pairs_n);
    for i in 0..pairs_n {
        let out_aid = outs[i];
        let in_aid = ins[i];
        let is_debut = !played_before.contains(&in_aid) && r7_set.contains(&in_aid);
        swaps.push((out_aid, in_aid, is_debut));
    }
    let dots: Vec<u8> = r7
        .iter()
        .map(|id| {
            if cur_set.contains(id) && !played_before.contains(id) {
                2
            } else if played_before.contains(id) || cur_set.contains(id) {
                1
            } else {
                0
            }
        })
        .collect();
    (swaps, dots)
}

/// 从 BP 界面 `main.blue_picks` / `main.red_picks` 读取某方本局 5 名首发选手 ID（兜底读 `DRAFT_OBS`）。
pub(crate) fn read_bp_side_lineup(
    ctx: &StableClient<'_>,
    st: &Arc<Mutex<PoState>>,
    board: &RotBoardData,
    tid: usize,
    is_blue: bool,
) -> Vec<usize> {
    let container = if is_blue {
        if ctx.ui_exists("main.blue_picks") {
            Some("main.blue_picks")
        } else if ctx.ui_exists("blue_picks") {
            Some("blue_picks")
        } else {
            None
        }
    } else if ctx.ui_exists("main.red_picks") {
        Some("main.red_picks")
    } else if ctx.ui_exists("red_picks") {
        Some("red_picks")
    } else {
        None
    };

    let mut out = Vec::with_capacity(5);
    if let Some(base) = container {
        let roster = client_team_athlete_names_cached(ctx, st, board, tid);
        for slot_name in ctx.ui_child_names(base) {
            let slot_path = format!("{base}.{slot_name}");
            let mut found = None;
            for sub in ["wait.name", "in_turn.name", "done.name", "name", "text"] {
                let p = format!("{slot_path}.{sub}");
                if let Some(aid) = ctx.ui_text(&p).and_then(|t| resolve_name_to_aid(&t, &roster)) {
                    found = Some(aid);
                    break;
                }
            }
            if let Some(aid) = found {
                if !out.contains(&aid) {
                    out.push(aid);
                }
            }
        }
    }
    if out.len() == 5 {
        return out;
    }
    if let Some(cached) = draft_obs_map()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&tid)
        .cloned()
    {
        if cached.len() == 5 {
            return cached;
        }
    }
    out
}

/// 在 BP 界面（`ClientSceneKindV1::Match`）识别当前进行的年总小组赛 BO5 `(mid, blue_tid, red_tid)`。
pub(crate) fn client_find_active_bp_group_match(
    ctx: &StableClient<'_>,
    cid: usize,
) -> Option<(usize, usize, usize)> {
    let blue_ui = ctx
        .ui_text("main.bottom.blue_side.name")
        .or_else(|| ctx.ui_text("bottom.blue_side.name"))
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let red_ui = ctx
        .ui_text("main.bottom.red_side.name")
        .or_else(|| ctx.ui_text("bottom.red_side.name"))
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let my_tid = ctx.player_team_id();
    let today = ctx
        .game_date()
        .map(|(y, m, d)| format!("{y:04}-{m:02}-{d:02}"))
        .unwrap_or_default();

    let mj = ctx.record_get_json(RecordKindV1::TournamentCompetition, cid, "group_matches")?;
    let mut best: Option<(i32, usize, usize, usize)> = None;
    for mid in parse_ids(&mj) {
        let date = client_match_get_json(ctx, mid, "date")
            .map(|s| s.trim_matches('"').to_string())
            .unwrap_or_default();
        if date.starts_with("2099") {
            continue;
        }
        let rs = client_match_get_json(ctx, mid, "running_state").unwrap_or_default();
        if rs.contains("Done") {
            continue;
        }
        let (Some(t1), Some(t2)) = client_match_normal_pair(ctx, mid) else {
            continue;
        };
        let n1 = ctx.team_name(t1).unwrap_or_default();
        let n2 = ctx.team_name(t2).unwrap_or_default();

        // 优先用 BP 底部蓝/红方队名精确判定蓝方和红方归属。
        if !blue_ui.is_empty() && !red_ui.is_empty() {
            if n1.trim() == blue_ui && n2.trim() == red_ui {
                return Some((mid, t1, t2));
            }
            if n2.trim() == blue_ui && n1.trim() == red_ui {
                return Some((mid, t2, t1));
            }
        }
        let involves_me = my_tid == Some(t1) || my_tid == Some(t2);
        if involves_me && (!today.is_empty() && date.starts_with(&today)) {
            let cand = (1, mid, t1, t2);
            if best.map_or(true, |b| cand.0 < b.0) {
                best = Some(cand);
            }
        }
    }
    best.map(|(_, m, b, r)| (m, b, r))
}

pub(crate) const ROT_BCAST_DUR_US: u64 = 2_800_000;
pub(crate) const ROT_BCAST_DOT_SFX_US: u64 = 850_000;

pub(crate) fn po_tick_match_bcast(ctx: &mut StableClient<'_>, st: &Arc<Mutex<PoState>>, dt_micros: u64) {
    let bp_ui_ready = ctx.ui_exists("main.blue_picks") || ctx.ui_exists("blue_picks");
    if bp_ui_ready {
        let board = po_read_rot_board(ctx);
        if board.ready {
            if let Some(cid) = client_active_champions_cid(ctx, &board) {
                if let Some((mid, blue_tid, red_tid)) = client_find_active_bp_group_match(ctx, cid)
                {
                    let rj = client_match_get_json(ctx, mid, "replays").unwrap_or_default();
                    let set_no = parse_ids(&rj).len() + 1;
                    let sig = format!("{mid}:{set_no}");
                    if st.lock().unwrap().bcast_last_sig != sig {
                        let blue_cur = read_bp_side_lineup(ctx, st, &board, blue_tid, true);
                        let red_cur = read_bp_side_lineup(ctx, st, &board, red_tid, false);
                    if blue_cur.len() == 5 && red_cur.len() == 5 {
                        let d8_set: HashSet<usize> = board.direct8.iter().copied().collect();
                        let my_tid = ctx.player_team_id();
                        let name_of = |aid: usize| -> String {
                            ctx.athlete_name(aid)
                                .or_else(|| ctx.record_get_string(RecordKindV1::Athlete, aid, "name"))
                                .unwrap_or_else(|| format!("#{aid}"))
                        };
                        let mut cards: Vec<RotBroadcastCard> = Vec::new();
                        for (tid, is_blue, cur_lineup) in
                            [(blue_tid, true, &blue_cur), (red_tid, false, &red_cur)]
                        {
                            if !d8_set.contains(&tid) {
                                continue;
                            }
                            let Some(te) = board.team_entry(tid) else {
                                continue;
                            };
                            let (_, _, played_before, history) =
                                client_match_series_state(ctx, mid, tid);
                            let prev_lineup: Vec<usize> = if let Some(last) = history.last() {
                                last.clone()
                            } else if te.r7_aids.len() >= 5 {
                                te.r7_aids[..5].to_vec()
                            } else {
                                continue;
                            };
                            let (raw_swaps, dot_states) = detect_rotation_swaps(
                                &prev_lineup,
                                cur_lineup,
                                &te.r7_aids,
                                &played_before,
                            );
                            if raw_swaps.is_empty() {
                                continue;
                            }
                            let swaps: Vec<RotSwapPair> = raw_swaps
                                .into_iter()
                                .map(|(o, i, d)| RotSwapPair {
                                    out_name: name_of(o),
                                    in_name: name_of(i),
                                    is_debut: d,
                                })
                                .collect();
                            cards.push(RotBroadcastCard {
                                team_name: ctx
                                    .team_name(tid)
                                    .unwrap_or_else(|| format!("#{tid}")),
                                is_opponent: my_tid != Some(tid),
                                is_blue_side: is_blue,
                                set_no,
                                swaps,
                                dot_states,
                            });
                        }
                        // 己方直进队与 AI 直进对手同局轮换时：己方优先播 2.8s，紧接着连播对手 2.8s。
                        cards.sort_by_key(|c| c.is_opponent as u8);
                        let mut s = st.lock().unwrap();
                        s.bcast_last_sig = sig;
                        if !cards.is_empty() {
                            let was_empty = s.bcast_queue.is_empty();
                            for c in cards {
                                s.bcast_queue.push_back(c);
                            }
                            if was_empty {
                                s.bcast_elapsed_us = 0;
                                s.bcast_enter_sfx = false;
                                s.bcast_dot_sfx = false;
                            }
                        }
                    }
                }
            }
        }
    }
    }

    // 推进当前卡片 2.8s 时间轴与关键帧音效。
    let step = dt_micros.min(100_000);
    let (mut play_enter, mut play_dot) = (false, false);
    {
        let mut s = st.lock().unwrap();
        if !s.bcast_queue.is_empty() {
            if !s.bcast_enter_sfx {
                s.bcast_enter_sfx = true;
                play_enter = true;
            }
            s.bcast_elapsed_us = s.bcast_elapsed_us.saturating_add(step);
            if !s.bcast_dot_sfx && s.bcast_elapsed_us >= ROT_BCAST_DOT_SFX_US {
                s.bcast_dot_sfx = true;
                if s.bcast_queue
                    .front()
                    .map_or(false, |c| c.dot_states.contains(&2))
                {
                    play_dot = true;
                }
            }
            if s.bcast_elapsed_us >= ROT_BCAST_DUR_US {
                s.bcast_queue.pop_front();
                s.bcast_elapsed_us = 0;
                s.bcast_enter_sfx = false;
                s.bcast_dot_sfx = false;
            }
        }
    }
    if play_enter {
        let _ = ctx.play_sound("asset/base/sound/sfx/pick_sfx", 0.70);
    }
    if play_dot {
        let _ = ctx.play_sound("asset/base/sound/sfx/countdown_highlight", 0.65);
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct RotBcastFrame {
    pub(crate) alpha: f32,
    pub(crate) offset_y: f32,
    pub(crate) shimmer_t: f32,
    pub(crate) swap_t: f32,
    pub(crate) dot_lit: bool,
    pub(crate) dot_pulse: f32,
}

/// 纯函数：计算 BP 开场 2.8s KPL 大师轮换转播横幅在 `elapsed_us` 时刻的三段缓动参数。
pub(crate) fn rot_bcast_frame(elapsed_us: u64) -> Option<RotBcastFrame> {
    if elapsed_us >= ROT_BCAST_DUR_US {
        return None;
    }
    if elapsed_us < 400_000 {
        let u = (elapsed_us as f32 / 400_000.0).clamp(0.0, 1.0);
        let ease = 1.0 - (1.0 - u).powi(3);
        Some(RotBcastFrame {
            alpha: ease,
            offset_y: -30.0 * (1.0 - ease),
            shimmer_t: u,
            swap_t: 0.0,
            dot_lit: false,
            dot_pulse: 0.0,
        })
    } else if elapsed_us < 2_350_000 {
        let su = ((elapsed_us - 400_000) as f32 / 380_000.0).clamp(0.0, 1.0);
        let swap_t = 1.0 - (1.0 - su).powi(3);
        let (dot_lit, dot_pulse) = if elapsed_us >= ROT_BCAST_DOT_SFX_US {
            let du = ((elapsed_us - ROT_BCAST_DOT_SFX_US) as f32 / 700_000.0).clamp(0.0, 1.0);
            (true, 1.0 - du)
        } else {
            (false, 0.0)
        };
        Some(RotBcastFrame {
            alpha: 1.0,
            offset_y: 0.0,
            shimmer_t: 1.0,
            swap_t,
            dot_lit,
            dot_pulse,
        })
    } else {
        let fu = ((elapsed_us - 2_350_000) as f32 / 450_000.0).clamp(0.0, 1.0);
        let fade = (1.0 - fu * fu).clamp(0.0, 1.0);
        Some(RotBcastFrame {
            alpha: fade,
            offset_y: -14.0 * (1.0 - fade),
            shimmer_t: 1.0,
            swap_t: 1.0,
            dot_lit: true,
            dot_pulse: 0.0,
        })
    }
}

pub(crate) fn pack_rgba(rgb: u32, alpha: f32) -> u32 {
    let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u32;
    ((rgb & 0x00FF_FFFF) << 8) | (a & 0xFF)
}

pub(crate) fn po_render_rot_overlay(ctx: &mut StableClient<'_>, st: &Arc<Mutex<PoState>>) {
    let (active_card, bcast_us, pulse) = {
        let s = st.lock().unwrap();
        if s.bcast_queue.is_empty() && s.lineup_pulse.is_none() {
            return;
        }
        (
            s.bcast_queue.front().cloned(),
            s.bcast_elapsed_us,
            s.lineup_pulse.clone(),
        )
    };

    let map = if ctx.draw_map_size("UI").is_some() {
        "UI"
    } else {
        "Default"
    };
    let (sw, sh) = ctx.draw_map_size(map).unwrap_or((1920.0, 1080.0));
    let cscene = ctx.client_scene_kind();

    // 1. BP 界面顶部 KPL 黑金流光大师轮换转播横幅（2.8s，不拦截任何鼠标操作）。
    if cscene == Some(ClientSceneKindV1::Match) {
        if let (Some(card), Some(fr)) = (active_card, rot_bcast_frame(bcast_us)) {
            let a = fr.alpha;
            let rows = card.swaps.len().clamp(1, 3);
            let bw = 760.0f32;
            let bh = 62.0 + (rows as f32) * 44.0;
            let bx = (sw - bw) * 0.5;
            let by = 58.0 + fr.offset_y;
            let z = 2600;

            // 投影 + 金色描边 + 曜石黑底板 + 蓝/红阵营侧翼灯带。
            let _ = ctx.draw_rect(
                map,
                bx - 4.0,
                by + 5.0,
                bw + 8.0,
                bh + 4.0,
                z,
                12.0,
                pack_rgba(0x040509, 0.55 * a),
            );
            let _ = ctx.draw_rect(
                map,
                bx - 1.5,
                by - 1.5,
                bw + 3.0,
                bh + 3.0,
                z + 1,
                11.0,
                pack_rgba(0xd4af37, 0.88 * a),
            );
            let _ = ctx.draw_rect(
                map,
                bx,
                by,
                bw,
                bh,
                z + 2,
                10.0,
                pack_rgba(0x0f121c, 0.94 * a),
            );
            let side_rgb = if card.is_blue_side { 0x3b82f6 } else { 0xef4444 };
            let _ = ctx.draw_rect(
                map,
                bx,
                by,
                7.0,
                bh,
                z + 3,
                4.0,
                pack_rgba(side_rgb, 0.96 * a),
            );

            // 入场顶部金光扫掠条。
            if fr.shimmer_t < 1.0 {
                let sx = bx + 12.0 + fr.shimmer_t * (bw - 144.0);
                let _ = ctx.draw_rect(
                    map,
                    sx,
                    by + 1.0,
                    120.0,
                    3.0,
                    z + 4,
                    1.5,
                    pack_rgba(0xffe58f, (1.0 - fr.shimmer_t * 0.5) * a),
                );
            }

            // 顶部铭牌胶囊 + 战队与局数标题。
            let _ = ctx.draw_rect(
                map,
                bx + 18.0,
                by + 10.0,
                148.0,
                24.0,
                z + 3,
                5.0,
                pack_rgba(0x2a2110, 0.95 * a),
            );
            let _ = ctx.draw_text(
                map,
                "KPL 大师轮换",
                "asset/base/font/set/bold",
                (bx + 18.0, by + 10.0, 148.0, 24.0),
                z + 4,
                13.0,
                pack_rgba(0xffd76a, a),
                TextAlignXV1::Center,
                TextAlignYV1::Center,
            );

            let side_tag = if card.is_opponent { "对手轮换 · " } else { "" };
            let head_title = format!(
                "{side_tag}{}  ·  年总小组赛 BO5 第 {} 局",
                card.team_name, card.set_no
            );
            let _ = ctx.draw_text(
                map,
                &head_title,
                "asset/base/font/set/bold",
                (bx + 178.0, by + 9.0, 356.0, 26.0),
                z + 4,
                15.0,
                pack_rgba(0xf8fafc, a),
                TextAlignXV1::Left,
                TextAlignYV1::Center,
            );

            // 右上角 7 人轮换灯珠进度条 + 0.85s 脉冲光环。
            let total_dots = card.dot_states.len();
            if total_dots > 0 {
                let lit_cnt = card
                    .dot_states
                    .iter()
                    .filter(|&&st_code| st_code == 1 || (st_code == 2 && fr.dot_lit))
                    .count();
                let prog_col = if lit_cnt >= total_dots {
                    0x37d5b3
                } else {
                    0xffd76a
                };
                let _ = ctx.draw_text(
                    map,
                    &format!("{lit_cnt}/{total_dots}"),
                    "asset/base/font/set/bold",
                    (bx + bw - 210.0, by + 10.0, 48.0, 24.0),
                    z + 4,
                    13.0,
                    pack_rgba(prog_col, a),
                    TextAlignXV1::Right,
                    TextAlignYV1::Center,
                );
                let start_cx = bx + bw - 148.0;
                let cy = by + 22.0;
                for (di, &st_code) in card.dot_states.iter().enumerate() {
                    let cx = start_cx + (di as f32) * 18.0;
                    if st_code == 2 && fr.dot_lit {
                        if fr.dot_pulse > 0.01 {
                            let halo_r = 6.5 + (1.0 - fr.dot_pulse) * 11.5;
                            let _ = ctx.draw_circle(
                                map,
                                cx,
                                cy,
                                halo_r,
                                z + 3,
                                pack_rgba(0xffd76a, 0.55 * fr.dot_pulse * a),
                            );
                        }
                        let _ = ctx.draw_circle(
                            map,
                            cx,
                            cy,
                            6.2,
                            z + 5,
                            pack_rgba(0xffd76a, a),
                        );
                    } else if st_code == 1 {
                        let _ = ctx.draw_circle(
                            map,
                            cx,
                            cy,
                            5.2,
                            z + 4,
                            pack_rgba(0x37d5b3, 0.95 * a),
                        );
                    } else {
                        let _ = ctx.draw_circle(
                            map,
                            cx,
                            cy,
                            4.8,
                            z + 4,
                            pack_rgba(0x32384a, 0.85 * a),
                        );
                    }
                }
            }

            let _ = ctx.draw_line(
                map,
                bx + 18.0,
                by + 42.0,
                bx + bw - 18.0,
                by + 42.0,
                1.0,
                z + 3,
                pack_rgba(0xd4af37, 0.30 * a),
            );

            // 换人对调双卡交叉位移。
            for (ri, swp) in card.swaps.iter().take(3).enumerate() {
                let ry = by + 51.0 + (ri as f32) * 44.0;
                let slide = (1.0 - fr.swap_t) * 18.0;
                let lx = bx + 22.0 - slide;
                let rx = bx + bw - 332.0 + slide;

                // 左卡：▼ 轮换下场
                let _ = ctx.draw_rect(
                    map,
                    lx,
                    ry,
                    310.0,
                    36.0,
                    z + 3,
                    7.0,
                    pack_rgba(0x1a1924, 0.92 * a),
                );
                let _ = ctx.draw_text(
                    map,
                    &format!("▼ 轮换下场   {}", swp.out_name),
                    "asset/base/font/set/regular",
                    (lx + 14.0, ry, 282.0, 36.0),
                    z + 4,
                    14.5,
                    pack_rgba(0x9ca3af, 0.92 * a),
                    TextAlignXV1::Left,
                    TextAlignYV1::Center,
                );

                // 中轴交汇徽标
                let _ = ctx.draw_text(
                    map,
                    "⇄",
                    "asset/base/font/set/bold",
                    (bx + bw * 0.5 - 24.0, ry, 48.0, 36.0),
                    z + 4,
                    18.0,
                    pack_rgba(0xffd76a, a),
                    TextAlignXV1::Center,
                    TextAlignYV1::Center,
                );

                // 右卡：▲ 轮换登场（首次登场带 ★首秀 高亮）
                let _ = ctx.draw_rect(
                    map,
                    rx - 1.0,
                    ry - 1.0,
                    312.0,
                    38.0,
                    z + 3,
                    8.0,
                    pack_rgba(if swp.is_debut { 0xffd76a } else { 0x37d5b3 }, 0.72 * a),
                );
                let _ = ctx.draw_rect(
                    map,
                    rx,
                    ry,
                    310.0,
                    36.0,
                    z + 4,
                    7.0,
                    pack_rgba(0x112a27, 0.96 * a),
                );
                let in_txt = if swp.is_debut {
                    format!("▲ 轮换登场   {}   ★首秀", swp.in_name)
                } else {
                    format!("▲ 轮换登场   {}", swp.in_name)
                };
                let _ = ctx.draw_text(
                    map,
                    &in_txt,
                    "asset/base/font/set/bold",
                    (rx + 14.0, ry, 282.0, 36.0),
                    z + 5,
                    14.5,
                    pack_rgba(if swp.is_debut { 0xfff3c4 } else { 0xecfdf5 }, a),
                    TextAlignXV1::Left,
                    TextAlignYV1::Center,
                );
            }
        }
    }

    // 2. 选手首发页（Lineup）排入待登场替补时的 0.9s 青金扫光 + 灯珠点亮条。
    if cscene == Some(ClientSceneKindV1::Lineup) {
        if let Some(p) = pulse {
            let u = (p.elapsed_us as f32 / LINEUP_PULSE_DUR_US as f32).clamp(0.0, 1.0);
            let a = if u < 0.15 {
                u / 0.15
            } else if u > 0.68 {
                ((1.0 - u) / 0.32).clamp(0.0, 1.0)
            } else {
                1.0
            };
            let pw = 560.0f32;
            let ph = 38.0f32;
            let (px, py) = match p.anchor_rect {
                Some((ax, ay, aw, _)) if aw > 50.0 => (ax + (aw - pw) * 0.5, (ay - 46.0).max(16.0)),
                _ => ((sw - pw) * 0.5, (sh - 220.0).max(60.0)),
            };
            let z = 2550;
            let _ = ctx.draw_rect(
                map,
                px - 1.5,
                py - 1.5,
                pw + 3.0,
                ph + 3.0,
                z,
                9.0,
                pack_rgba(0x37d5b3, 0.85 * a),
            );
            let _ = ctx.draw_rect(
                map,
                px,
                py,
                pw,
                ph,
                z + 1,
                8.0,
                pack_rgba(0x0d2124, 0.94 * a),
            );
            let sweep_x = px + 8.0 + u * (pw - 96.0);
            let _ = ctx.draw_rect(
                map,
                sweep_x,
                py + 2.0,
                80.0,
                3.0,
                z + 2,
                1.5,
                pack_rgba(0xffd76a, (1.0 - u * 0.6) * a),
            );
            let lit_n = p.dot_states.iter().filter(|&&v| v > 0).count();
            let tot_n = p.dot_states.len();
            let msg = format!(
                "★ 已排入轮换替补：{}  （大师轮换覆盖 {lit_n}/{tot_n}）",
                p.debut_name
            );
            let _ = ctx.draw_text(
                map,
                &msg,
                "asset/base/font/set/bold",
                (px + 16.0, py, pw - 168.0, ph),
                z + 3,
                13.5,
                pack_rgba(0xf4fffc, a),
                TextAlignXV1::Left,
                TextAlignYV1::Center,
            );
            let d0 = px + pw - 140.0;
            let cy = py + ph * 0.5;
            for (di, &st_code) in p.dot_states.iter().enumerate() {
                let cx = d0 + (di as f32) * 17.0;
                if st_code == 2 {
                    let halo = 5.5 + u * 9.0;
                    let _ = ctx.draw_circle(
                        map,
                        cx,
                        cy,
                        halo,
                        z + 2,
                        pack_rgba(0xffd76a, (1.0 - u) * 0.65 * a),
                    );
                    let _ = ctx.draw_circle(map, cx, cy, 5.6, z + 4, pack_rgba(0xffd76a, a));
                } else if st_code == 1 {
                    let _ = ctx.draw_circle(map, cx, cy, 4.8, z + 3, pack_rgba(0x37d5b3, a));
                } else {
                    let _ = ctx.draw_circle(map, cx, cy, 4.4, z + 3, pack_rgba(0x32384a, 0.85 * a));
                }
            }
        }
    }
}

