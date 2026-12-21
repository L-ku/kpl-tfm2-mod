use crate::*;

// ============================ 客户端：Home 第 5 页签「荣誉殿堂」（v2.3.0） ============================
//
// 展示服务端落盘的 `kpl_honor_board`：
// - 左栏：当前选中赛事（默认最新一届）的完整 KPL 荣誉榜：
//     顶部黑金冠军卡（冠军队徽、比分、亚军、总决赛 FMVP + 招牌英雄头像 + 「观看颁奖典礼」按钮）
//     中部 2×2 核心荣誉卡（常规赛 MVP / 季后赛 MVP / 最佳新秀 / 突破战队 & 最佳主教练）
//     底部双视图切换（五大分路王带五路原生图标与招牌英雄头像 / KPL 最佳一二三阵 15 人）
// - 右栏：历届 KPL 荣誉墙（按时间倒序归档春/夏/世挑杯/年总/年度荣耀盛典及席位赛升降记录），
//     点击任意一届即刻在左栏切换详情，并可随时重播该届「KPL 颁奖盛典」全屏动画。

pub(crate) const HON_TAG_PATH: &str = "main.po_ui.panel.header.hon_tab";
pub(crate) const HON_HIST_SLOTS: usize = 24;

pub(crate) const LANE_ICON_PATHS: [&str; 5] = [
    "asset/base/ui/icons/top",
    "asset/base/ui/icons/jungle",
    "asset/base/ui/icons/mid",
    "asset/base/ui/icons/bottom",
    "asset/base/ui/icons/support",
];

/// 客户端读 `kpl_honor_board` 并按时间倒序返回（最新事件在前）。
pub(crate) fn po_read_honor_events(ctx: &StableClient<'_>) -> Vec<HonorEvent> {
    let Some(raw) = ctx.save_get_string(HONOR_BOARD_KEY) else {
        return Vec::new();
    };
    let mut evs = HonorEvent::parse_all(&raw);
    evs.reverse();
    evs
}

/// Home 综合赛制面板第 5 页签「荣誉殿堂」（`page == 4`）静态骨架。
///
/// ⚠️ `.ui` 源码内严禁出现任何双斜杠注释，且除弹窗根外严禁写 `z:`。
pub(crate) fn hon_page_src() -> String {
    let mut s = String::from(
        r#"
#hon:empty {
  x: 16px;
  y: 80px;
  width: 1568px;
  height: 872px;
  visible: false;

  #hero:color {
    x: 0px;
    y: 0px;
    width: 840px;
    height: 176px;
    color: #1b1d29ff;
    rounding: Uniform { rounding: 10; }
    ignore_event: true;

    #gold_bar:color {
      x: 0px;
      y: 0px;
      width: 840px;
      height: 4px;
      color: #d4af37ff;
      rounding: Uniform { rounding: 2; }
      ignore_event: true;
    }

    #crown:image {
      x: 18px;
      y: 16px;
      width: 22px;
      height: 22px;
      source: "asset/base/ui/icons/crown";
      ignore_event: true;
    }

    #ev_title:label {
      @"asset/base/style/main#bold_label";
      x: 46px;
      y: 12px;
      width: 560px;
      height: 30px;
      size: 19;
      color: #ffd76aff;
      align_x: Left;
      align_y: Center;
      text: "KPL 荣誉殿堂";
      ignore_event: true;
    }

    #champ_slot:color {
      x: 18px;
      y: 54px;
      width: 64px;
      height: 64px;
      color: #12141eff;
      rounding: Uniform { rounding: 10; }
      ignore_event: true;

      #logo:image {
        width: 52px;
        height: 52px;
        anchor_x: 0.5;
        pivot_x: 0.5;
        anchor_y: 0.5;
        pivot_y: 0.5;
        ignore_event: true;
      }
    }

    #champ_lbl:label {
      @"asset/base/style/main#label";
      x: 94px;
      y: 54px;
      width: 280px;
      height: 18px;
      size: 12;
      color: #8a93a6ff;
      align_x: Left;
      align_y: Center;
      text: "总冠军";
      ignore_event: true;
    }

    #champ_name:label {
      @"asset/base/style/main#bold_label";
      x: 94px;
      y: 74px;
      width: 310px;
      height: 32px;
      size: 22;
      color: #ffffffff;
      align_x: Left;
      align_y: Center;
      text: "待决出";
      ignore_event: true;
    }

    #champ_sub:label {
      @"asset/base/style/main#label";
      x: 94px;
      y: 108px;
      width: 340px;
      height: 22px;
      size: 13;
      color: #a3a9b6ff;
      align_x: Left;
      align_y: Center;
      text: "";
      ignore_event: true;
    }

    #seat_note:label {
      @"asset/base/style/main#label";
      x: 18px;
      y: 142px;
      width: 420px;
      height: 22px;
      size: 12;
      color: #37d5b3ff;
      align_x: Left;
      align_y: Center;
      text: "";
      ignore_event: true;
    }

    #fmvp_box:color {
      x: 444px;
      y: 52px;
      width: 380px;
      height: 112px;
      color: #141724ff;
      rounding: Uniform { rounding: 8; }
      ignore_event: true;

      #fmvp_tag:label {
        @"asset/base/style/main#bold_label";
        x: 12px;
        y: 8px;
        width: 200px;
        height: 20px;
        size: 13;
        color: #ffd76aff;
        align_x: Left;
        align_y: Center;
        text: "总决赛 FMVP";
        ignore_event: true;
      }

      #fmvp_name:label {
        @"asset/base/style/main#bold_label";
        x: 12px;
        y: 30px;
        width: 280px;
        height: 30px;
        size: 20;
        color: #f8fafcff;
        align_x: Left;
        align_y: Center;
        text: "-";
        ignore_event: true;
      }

      #fmvp_stat:label {
        @"asset/base/style/main#label";
        x: 12px;
        y: 62px;
        width: 280px;
        height: 42px;
        size: 12;
        color: #9ca3afff;
        align_x: Left;
        align_y: Top;
        text: "";
        ignore_event: true;
      }

      #champ_icon_slot:color {
        x: 304px;
        y: 20px;
        width: 62px;
        height: 62px;
        color: #1e2233ff;
        rounding: Uniform { rounding: 8; }
        ignore_event: true;

        #cicon:image {
          width: 52px;
          height: 52px;
          anchor_x: 0.5;
          pivot_x: 0.5;
          anchor_y: 0.5;
          pivot_y: 0.5;
          ignore_event: true;
        }
      }

      #fmvp_ch_lbl:label {
        @"asset/base/style/main#label";
        x: 296px;
        y: 85px;
        width: 78px;
        height: 18px;
        size: 11;
        color: #ffd76aff;
        align_x: Center;
        align_y: Center;
        text: "招牌英雄";
        ignore_event: true;
      }
    }
  }

  #gala_play:color_icon_button {
    @"asset/base/style/main#secondary_button";
    x: 660px;
    y: 12px;
    width: 164px;
    height: 32px;
    text: {
      text: "观看颁奖典礼";
      font: "asset/base/font/set/bold";
      size: 13;
      align_x: Center;
      align_y: Center;
    }
  }
"#,
    );

    // 中部 2×2 核心荣誉卡片（c0..c3）
    let card_titles = [
        ("c0", 0, 188, "KPL 常规赛 MVP", "asset/base/ui/icons/fi-sr-star"),
        ("c1", 428, 188, "KPL 季后赛 MVP", "asset/base/ui/icons/crown_silver"),
        ("c2", 0, 310, "KPL 赛季最佳新秀", "asset/base/ui/icons/fi-sr-star"),
        ("c3", 428, 310, "突破战队 & 最佳主教练", "asset/base/ui/icons/coach"),
    ];
    for (id, cx, cy, ttl, icon) in card_titles {
        s.push_str(&format!(
            r#"
  #{id}:color {{
    x: {cx}px;
    y: {cy}px;
    width: 412px;
    height: 112px;
    color: #1d1f2bff;
    rounding: Uniform {{ rounding: 8; }}
    ignore_event: true;

    #ic:image {{
      x: 12px;
      y: 12px;
      width: 18px;
      height: 18px;
      source: "{icon}";
      ignore_event: true;
    }}

    #ttl:label {{
      @"asset/base/style/main#bold_label";
      x: 36px;
      y: 10px;
      width: 360px;
      height: 22px;
      size: 13;
      color: #37d5b3ff;
      align_x: Left;
      align_y: Center;
      text: "{ttl}";
      ignore_event: true;
    }}

    #lslot:color {{
      x: 12px;
      y: 42px;
      width: 42px;
      height: 42px;
      color: #141621ff;
      rounding: Uniform {{ rounding: 8; }}
      ignore_event: true;

      #logo:image {{
        width: 34px;
        height: 34px;
        anchor_x: 0.5;
        pivot_x: 0.5;
        anchor_y: 0.5;
        pivot_y: 0.5;
        ignore_event: true;
      }}
    }}

    #main:label {{
      @"asset/base/style/main#bold_label";
      x: 64px;
      y: 38px;
      width: 336px;
      height: 26px;
      size: 16;
      color: #f8fafcff;
      align_x: Left;
      align_y: Center;
      text: "尚未评选";
      ignore_event: true;
    }}

    #sub:label {{
      @"asset/base/style/main#label";
      x: 64px;
      y: 66px;
      width: 336px;
      height: 38px;
      size: 12;
      color: #9ca3afff;
      align_x: Left;
      align_y: Top;
      text: "";
      ignore_event: true;
    }}
  }}
"#
        ));
    }

    // 底部五大分路王 / 最佳阵容双视图切换区
    s.push_str(
        r#"
  #bot_bg:color {
    x: 0px;
    y: 434px;
    width: 840px;
    height: 428px;
    color: #1d1f2bff;
    rounding: Uniform { rounding: 10; }
    ignore_event: true;
  }

  #mode_lk:color_icon_button {
    @"asset/base/style/main#secondary_button";
    x: 14px;
    y: 446px;
    width: 146px;
    height: 32px;
    text: {
      text: "五大分路王";
      font: "asset/base/font/set/bold";
      size: 13;
      align_x: Center;
      align_y: Center;
    }
  }

  #mode_ap:color_icon_button {
    @"asset/base/style/main#secondary_button";
    x: 168px;
    y: 446px;
    width: 196px;
    height: 32px;
    text: {
      text: "KPL 最佳阵容 (一/二/三阵)";
      font: "asset/base/font/set/bold";
      size: 13;
      align_x: Center;
      align_y: Center;
    }
  }

  #rule_hint:label {
    @"asset/base/style/main#label";
    x: 376px;
    y: 446px;
    width: 448px;
    height: 32px;
    size: 12;
    color: #8a93a6ff;
    align_x: Right;
    align_y: Center;
    text: "全 18 队三轮含卡位赛加权：S×1.15 / A×1.00 / B×0.85";
    ignore_event: true;
  }

  #lk_box:empty {
    x: 14px;
    y: 488px;
    width: 812px;
    height: 364px;
"#,
    );

    // 五大分路王 5 行
    for lane in 0..5 {
        let ry = lane * 71;
        let icon = LANE_ICON_PATHS[lane];
        let title = LANE_KING_TITLES[lane];
        s.push_str(&format!(
            r#"
    #lk{lane}:color {{
      x: 0px;
      y: {ry}px;
      width: 812px;
      height: 64px;
      color: #151722ff;
      rounding: Uniform {{ rounding: 8; }}
      ignore_event: true;

      #lic:image {{
        x: 12px;
        y: 19px;
        width: 26px;
        height: 26px;
        source: "{icon}";
        ignore_event: true;
      }}

      #lttl:label {{
        @"asset/base/style/main#bold_label";
        x: 46px;
        y: 10px;
        width: 112px;
        height: 44px;
        size: 14;
        color: #ffd76aff;
        align_x: Left;
        align_y: Center;
        text: "{title}";
        ignore_event: true;
      }}

      #lslot:color {{
        x: 162px;
        y: 14px;
        width: 36px;
        height: 36px;
        color: #1f2233ff;
        rounding: Uniform {{ rounding: 6; }}
        ignore_event: true;

        #logo:image {{
          width: 28px;
          height: 28px;
          anchor_x: 0.5;
          pivot_x: 0.5;
          anchor_y: 0.5;
          pivot_y: 0.5;
          ignore_event: true;
        }}
      }}

      #pname:label {{
        @"asset/base/style/main#bold_label";
        x: 208px;
        y: 8px;
        width: 490px;
        height: 24px;
        size: 15;
        color: #f8fafcff;
        align_x: Left;
        align_y: Center;
        text: "待揭晓";
        ignore_event: true;
      }}

      #pstat:label {{
        @"asset/base/style/main#label";
        x: 208px;
        y: 34px;
        width: 520px;
        height: 22px;
        size: 12;
        color: #9ca3afff;
        align_x: Left;
        align_y: Center;
        text: "";
        ignore_event: true;
      }}

      #cslot:color {{
        x: 750px;
        y: 10px;
        width: 44px;
        height: 44px;
        color: #1f2233ff;
        rounding: Uniform {{ rounding: 6; }}
        ignore_event: true;

        #cicon:image {{
          width: 38px;
          height: 38px;
          anchor_x: 0.5;
          pivot_x: 0.5;
          anchor_y: 0.5;
          pivot_y: 0.5;
          ignore_event: true;
        }}
      }}
    }}
"#
        ));
    }
    s.push_str("  }\n");

    // KPL 最佳阵容 3 档 × 5 路 = 15 张紧凑卡
    s.push_str(
        r#"
  #ap_box:empty {
    x: 14px;
    y: 488px;
    width: 812px;
    height: 364px;
    visible: false;
"#,
    );
    let tier_meta = [
        (0usize, "最佳一阵", "#ffd76aff"),
        (1usize, "最佳二阵", "#37d5b3ff"),
        (2usize, "最佳三阵", "#94a3b8ff"),
    ];
    for (ti, tlbl, tcol) in tier_meta {
        let ty = ti * 120;
        s.push_str(&format!(
            r#"
    #ap_h{ti}:label {{
      @"asset/base/style/main#bold_label";
      x: 2px;
      y: {ty}px;
      width: 240px;
      height: 22px;
      size: 13;
      color: {tcol};
      align_x: Left;
      align_y: Center;
      text: "KPL {tlbl}";
      ignore_event: true;
    }}
"#
        ));
        for lane in 0..5 {
            let cx = lane * 164;
            let cy = ty + 24;
            let lnm = LANE_NAMES_CN[lane];
            s.push_str(&format!(
                r#"
    #ap_{ti}_{lane}:color {{
      x: {cx}px;
      y: {cy}px;
      width: 156px;
      height: 88px;
      color: #151722ff;
      rounding: Uniform {{ rounding: 6; }}
      ignore_event: true;

      #bar:color {{
        x: 0px;
        y: 0px;
        width: 156px;
        height: 3px;
        color: {tcol};
        ignore_event: true;
      }}

      #pos:label {{
        @"asset/base/style/main#label";
        x: 8px;
        y: 6px;
        width: 84px;
        height: 16px;
        size: 11;
        color: #8a93a6ff;
        align_x: Left;
        align_y: Center;
        text: "{lnm}";
        ignore_event: true;
      }}

      #tag:label {{
        @"asset/base/style/main#bold_label";
        x: 112px;
        y: 6px;
        width: 36px;
        height: 16px;
        size: 11;
        color: {tcol};
        align_x: Right;
        align_y: Center;
        text: "";
        ignore_event: true;
      }}

      #lslot:color {{
        x: 8px;
        y: 28px;
        width: 28px;
        height: 28px;
        color: #1e2233ff;
        rounding: Uniform {{ rounding: 5; }}
        ignore_event: true;

        #logo:image {{
          width: 22px;
          height: 22px;
          anchor_x: 0.5;
          pivot_x: 0.5;
          anchor_y: 0.5;
          pivot_y: 0.5;
          ignore_event: true;
        }}
      }}

      #nm:label {{
        @"asset/base/style/main#bold_label";
        x: 42px;
        y: 26px;
        width: 108px;
        height: 22px;
        size: 14;
        color: #f8fafcff;
        align_x: Left;
        align_y: Center;
        text: "-";
        ignore_event: true;
      }}

      #tm:label {{
        @"asset/base/style/main#label";
        x: 42px;
        y: 47px;
        width: 108px;
        height: 16px;
        size: 11;
        color: #9ca3afff;
        align_x: Left;
        align_y: Center;
        text: "";
        ignore_event: true;
      }}

      #sc:label {{
        @"asset/base/style/main#label";
        x: 8px;
        y: 66px;
        width: 140px;
        height: 18px;
        size: 11;
        color: #8a93a6ff;
        align_x: Left;
        align_y: Center;
        text: "";
        ignore_event: true;
      }}
    }}
"#
            ));
        }
    }
    s.push_str("  }\n");

    // 右栏：历届 KPL 荣耀档案滚动列表（固定 24 个可点击历史槽位）
    let contents_h = HON_HIST_SLOTS * 64 + 16;
    s.push_str(&format!(
        r#"
  #rbox:color {{
    x: 856px;
    y: 0px;
    width: 712px;
    height: 862px;
    color: #1d1f2bff;
    rounding: Uniform {{ rounding: 10; }}
    ignore_event: true;

    #rtitle:label {{
      @"asset/base/style/main#bold_label";
      x: 18px;
      y: 12px;
      width: 480px;
      height: 28px;
      size: 18;
      color: #f4fffcff;
      align_x: Left;
      align_y: Center;
      text: "KPL 历届荣誉墙 & 年度盛典";
      ignore_event: true;
    }}

    #rhint:label {{
      @"asset/base/style/main#label";
      x: 18px;
      y: 40px;
      width: 676px;
      height: 20px;
      size: 12;
      color: #8a93a6ff;
      align_x: Left;
      align_y: Center;
      text: "点击任意一届在左侧切换完整荣誉，随时可点上方「观看颁奖典礼」重播盛典动画";
      ignore_event: true;
    }}
  }}

  #hlist:scroll_view {{
    x: 870px;
    y: 70px;
    width: 684px;
    height: 778px;
    speed: 100;
    bar_width: 6;
    bar: {{
      source: "asset/base/sprite/white";
      color: #d4af37ff;
      hover: {{ color: #ffe58fff; }}
    }}
    back: {{
      source: "asset/base/sprite/white";
      color: #2a2c38ff;
    }}

    #contents:empty {{
      width: 668px;
      height: {contents_h}px;
      child_type: TopToBottom {{
        spacing: 6px;
      }}
    }}
  }}

  #empty_hint:label {{
    @"asset/base/style/main#label";
    x: 882px;
    y: 92px;
    width: 640px;
    height: 44px;
    size: 14;
    color: #8a93a6ff;
    align_x: Left;
    align_y: Top;
    text: "尚未产生已归档的 KPL 荣誉记录（常规赛收官或季后赛/国际杯完赛后自动载入）";
    ignore_event: true;
  }}
}}
"#
    ));
    s
}

/// 历届荣誉墙单行（可点击按钮），动态增量挂进 `#hon.hlist.contents`。
pub(crate) fn hon_hist_row_src(idx: usize) -> String {
    format!(
        r#"
#hev{idx}:color_icon_button {{
  width: 664px;
  height: 58px;
  btn: {{
    color: #141722ff;
    hover: {{ color: #202638ff; }}
  }}
  text: {{
    text: "";
    font: "asset/base/font/set/bold";
    size: 14;
    color: #f8fafcff;
    align_x: Left;
    align_y: Center;
  }}

  #badge:label {{
    @"asset/base/style/main#bold_label";
    x: 10px;
    y: 6px;
    width: 74px;
    height: 20px;
    size: 11;
    color: #ffd76aff;
    align_x: Left;
    align_y: Center;
    text: "";
    ignore_event: true;
  }}

  #title:label {{
    @"asset/base/style/main#bold_label";
    x: 86px;
    y: 4px;
    width: 240px;
    height: 24px;
    size: 14;
    color: #f8fafcff;
    align_x: Left;
    align_y: Center;
    text: "";
    ignore_event: true;
  }}

  #lslot:color {{
    x: 332px;
    y: 13px;
    width: 32px;
    height: 32px;
    color: #1f2233ff;
    rounding: Uniform {{ rounding: 6; }}
    ignore_event: true;

    #logo:image {{
      width: 26px;
      height: 26px;
      anchor_x: 0.5;
      pivot_x: 0.5;
      anchor_y: 0.5;
      pivot_y: 0.5;
      ignore_event: true;
    }}
  }}

  #champ:label {{
    @"asset/base/style/main#bold_label";
    x: 372px;
    y: 4px;
    width: 282px;
    height: 24px;
    size: 14;
    color: #37d5b3ff;
    align_x: Left;
    align_y: Center;
    text: "";
    ignore_event: true;
  }}

  #sub:label {{
    @"asset/base/style/main#label";
    x: 10px;
    y: 32px;
    width: 644px;
    height: 20px;
    size: 12;
    color: #9ca3afff;
    align_x: Left;
    align_y: Center;
    text: "";
    ignore_event: true;
  }}
}}
"#
    )
}

fn set_logo_or_hide(ctx: &mut StableClient<'_>, img_path: &str, tid: usize) {
    if tid == usize::MAX {
        let _ = ctx.ui_set_visible(img_path, false);
        return;
    }
    if let Some(logo) = ctx.record_get_string(RecordKindV1::Team, tid, "logo") {
        if !logo.is_empty() && ctx.ui_set_team_logo(img_path, &logo) {
            let _ = ctx.ui_set_visible(img_path, true);
            return;
        }
    }
    let _ = ctx.ui_set_visible(img_path, false);
}

fn set_champ_or_hide(ctx: &mut StableClient<'_>, img_path: &str, champ: &str, size: f32) {
    if champ.is_empty() {
        let _ = ctx.ui_set_visible(img_path, false);
        return;
    }
    if ctx.ui_set_champion_icon(img_path, champ, size, size, 2.0) {
        let _ = ctx.ui_set_visible(img_path, true);
    } else {
        let _ = ctx.ui_set_visible(img_path, false);
    }
}

pub(crate) fn po_bind_hon_mode(
    ctx: &mut StableClient<'_>,
    st: &Arc<Mutex<PoState>>,
    path: &str,
    mode: u8,
) {
    let last = Arc::new(AtomicU64::new(u64::MAX));
    let run = {
        let st = st.clone();
        let last = last.clone();
        move |_c: &mut StableClient<'_>| {
            let f = {
                let mut s = st.lock().unwrap();
                s.events = s.events.saturating_add(1);
                s.frames
            };
            if !po_press_is_new(last.load(Ordering::SeqCst), f) {
                return;
            }
            last.store(f, Ordering::SeqCst);
            let mut s = st.lock().unwrap();
            s.hon_mode = mode;
            s.dirty = true;
            s.page_sigs[4].clear();
        }
    };
    let r1 = run.clone();
    let _ = ctx.ui_register_click(path, "", move |c| r1(c));
    let r2 = run;
    let _ = ctx.ui_register_path_events(path, move |c| {
        if c.ui_current_event()
            .map_or(true, |e| e.kind == Some(UiEventKindV1::Click))
        {
            r2(c);
        }
    });
}

pub(crate) fn po_bind_hon_hist(
    ctx: &mut StableClient<'_>,
    st: &Arc<Mutex<PoState>>,
    path: &str,
    idx: usize,
) {
    let last = Arc::new(AtomicU64::new(u64::MAX));
    let run = {
        let st = st.clone();
        let last = last.clone();
        move |_c: &mut StableClient<'_>| {
            let f = {
                let mut s = st.lock().unwrap();
                s.events = s.events.saturating_add(1);
                s.frames
            };
            if !po_press_is_new(last.load(Ordering::SeqCst), f) {
                return;
            }
            last.store(f, Ordering::SeqCst);
            let mut s = st.lock().unwrap();
            if let Some(id) = s.hon_hist_ids.get(idx).cloned() {
                s.hon_sel_id = id;
                s.dirty = true;
                s.page_sigs[4].clear();
            }
        }
    };
    let r1 = run.clone();
    let _ = ctx.ui_register_click(path, "", move |c| r1(c));
    let r2 = run;
    let _ = ctx.ui_register_path_events(path, move |c| {
        if c.ui_current_event()
            .map_or(true, |e| e.kind == Some(UiEventKindV1::Click))
        {
            r2(c);
        }
    });
}

pub(crate) fn po_bind_hon_gala_btn(
    ctx: &mut StableClient<'_>,
    st: &Arc<Mutex<PoState>>,
    path: &str,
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
            let target_id = st.lock().unwrap().hon_sel_id.clone();
            if !target_id.is_empty() {
                // 关闭综合赛制面板，立即启动「KPL 颁奖盛典」全屏交互动画
                {
                    let mut s = st.lock().unwrap();
                    s.open = false;
                    s.applied_page = None;
                }
                if c.ui_exists(PO_UI_PATH) {
                    let _ = c.ui_set_visible(PO_UI_PATH, false);
                }
                gala_start_for_event(c, &st, &target_id);
            }
        }
    };
    let r1 = run.clone();
    let _ = ctx.ui_register_click(path, "", move |c| r1(c));
    let r2 = run;
    let _ = ctx.ui_register_path_events(path, move |c| {
        if c.ui_current_event()
            .map_or(true, |e| e.kind == Some(UiEventKindV1::Click))
        {
            r2(c);
        }
    });
}

/// 刷新「荣誉殿堂」第 5 页签的全部内容（仅在签名变化时调用）。
pub(crate) fn po_redraw_honors(ctx: &mut StableClient<'_>, st: &Arc<Mutex<PoState>>) {
    let base = format!("{PO_UI_PATH}.panel.hon");
    if !ctx.ui_exists(&base) {
        return;
    }
    let evs = po_read_honor_events(ctx);
    let (mut sel_id, mode, hist_built) = {
        let s = st.lock().unwrap();
        (s.hon_sel_id.clone(), s.hon_mode, s.hon_hist_rows)
    };

    // 确定当前展示的选中事件（默认最新一届）
    let sel_ev = evs
        .iter()
        .find(|e| e.id == sel_id)
        .or_else(|| evs.first());
    if let Some(ev) = sel_ev {
        sel_id = ev.id.clone();
    } else {
        sel_id.clear();
    }
    {
        let mut s = st.lock().unwrap();
        s.hon_sel_id = sel_id.clone();
        s.hon_hist_ids = evs.iter().take(HON_HIST_SLOTS).map(|e| e.id.clone()).collect();
    }

    // 视图模式切换（0 = 五大分路王 / 1 = 最佳阵容）
    let _ = ctx.ui_set_visible(&format!("{base}.lk_box"), mode == 0);
    let _ = ctx.ui_set_visible(&format!("{base}.ap_box"), mode == 1);
    for (p, active) in [
        (format!("{base}.mode_lk"), mode == 0),
        (format!("{base}.mode_ap"), mode == 1),
    ] {
        let style = if active {
            "btn: { color: #d4af37ff; } text: { color: #11131cff; }"
        } else {
            "btn: { color: #282c3dff; } text: { color: #cbd5e1ff; }"
        };
        let _ = ctx.ui_set_properties(&p, style);
    }

    // 右栏历届荣誉墙
    let _ = ctx.ui_set_visible(&format!("{base}.empty_hint"), evs.is_empty());
    let contents = format!("{base}.hlist.contents");
    for i in 0..hist_built.min(HON_HIST_SLOTS) {
        let row = format!("{contents}.hev{i}");
        let Some(ev) = evs.get(i) else {
            let _ = ctx.ui_set_visible(&row, false);
            continue;
        };
        let _ = ctx.ui_set_visible(&row, true);
        let is_sel = ev.id == sel_id;
        let bg = if is_sel {
            "btn: { color: #263442ff; hover: { color: #2f4254ff; } }"
        } else {
            "btn: { color: #141722ff; hover: { color: #202638ff; } }"
        };
        let _ = ctx.ui_set_properties(&row, bg);
        let badge = match ev.kind.as_str() {
            "annual" => "年度盛典",
            "cup" => "国际大赛",
            _ if ev.stage == "final" => "KPL 赛季",
            _ => "常规赛榜",
        };
        let _ = ctx.ui_set_text(&format!("{row}.badge"), badge);
        let _ = ctx.ui_set_text(&format!("{row}.title"), &ev.title);
        set_logo_or_hide(ctx, &format!("{row}.lslot.logo"), ev.champ_tid);
        let champ_txt = if !ev.champ_name.is_empty() {
            if !ev.final_score.is_empty() {
                format!("冠军 {} ({})", ev.champ_name, ev.final_score)
            } else {
                format!("冠军 {}", ev.champ_name)
            }
        } else if !ev.reg_mvp_name.is_empty() {
            format!("常规赛 MVP {}", ev.reg_mvp_name)
        } else {
            "进行中".into()
        };
        let _ = ctx.ui_set_text(&format!("{row}.champ"), &champ_txt);
        let mut sub_parts = Vec::new();
        if !ev.fmvp_name.is_empty() {
            sub_parts.push(format!("FMVP: {}", ev.fmvp_name));
        }
        if !ev.reg_mvp_name.is_empty() {
            let lbl = if ev.kind == "annual" { "年度最佳选手" } else { "常规赛MVP" };
            sub_parts.push(format!("{}: {}", lbl, ev.reg_mvp_name));
        }
        if !ev.seat_note.is_empty() {
            sub_parts.push(ev.seat_note.clone());
        }
        let _ = ctx.ui_set_text(&format!("{row}.sub"), &sub_parts.join("  ·  "));
    }

    // 左栏选中赛事详情
    let Some(ev) = sel_ev else {
        let _ = ctx.ui_set_visible(&format!("{base}.gala_play"), false);
        let _ = ctx.ui_set_text(&format!("{base}.hero.ev_title"), "KPL 荣誉殿堂（暂无已归档赛季）");
        let _ = ctx.ui_set_text(&format!("{base}.hero.champ_name"), "静候王者诞生");
        let _ = ctx.ui_set_text(&format!("{base}.hero.champ_sub"), "常规赛收官后将自动公布最佳阵容、五大分路王与常规赛 MVP");
        let _ = ctx.ui_set_text(&format!("{base}.hero.seat_note"), "");
        let _ = ctx.ui_set_text(&format!("{base}.hero.fmvp_box.fmvp_name"), "-");
        let _ = ctx.ui_set_text(&format!("{base}.hero.fmvp_box.fmvp_stat"), "");
        set_logo_or_hide(ctx, &format!("{base}.hero.champ_slot.logo"), usize::MAX);
        set_champ_or_hide(ctx, &format!("{base}.hero.fmvp_box.champ_icon_slot.cicon"), "", 48.0);
        return;
    };

    let _ = ctx.ui_set_visible(&format!("{base}.gala_play"), true);
    let _ = ctx.ui_set_text(&format!("{base}.hero.ev_title"), &ev.title);
    let is_ann = ev.kind == "annual";
    let _ = ctx.ui_set_text(
        &format!("{base}.hero.champ_lbl"),
        if is_ann { "年度总决赛冠军" } else { "总冠军" },
    );
    let _ = ctx.ui_set_text(
        &format!("{base}.hero.champ_name"),
        if ev.champ_name.is_empty() { "季后赛激战中" } else { &ev.champ_name },
    );
    let champ_sub = if !ev.runner_name.is_empty() {
        format!("总决赛 {} 击败 亚军 {}", ev.final_score, ev.runner_name)
    } else {
        "常规赛荣誉已揭晓，总冠军与 FMVP 将在季后赛总决赛后揭晓".into()
    };
    let _ = ctx.ui_set_text(&format!("{base}.hero.champ_sub"), &champ_sub);
    let _ = ctx.ui_set_text(&format!("{base}.hero.seat_note"), &ev.seat_note);
    set_logo_or_hide(ctx, &format!("{base}.hero.champ_slot.logo"), ev.champ_tid);

    let fmvp_lbl = if is_ann {
        "年总 FMVP"
    } else if ev.kind == "cup" {
        "赛事 FMVP"
    } else {
        "总决赛 FMVP"
    };
    let _ = ctx.ui_set_text(&format!("{base}.hero.fmvp_box.fmvp_tag"), fmvp_lbl);
    let _ = ctx.ui_set_text(
        &format!("{base}.hero.fmvp_box.fmvp_name"),
        if ev.fmvp_name.is_empty() {
            "待揭晓".into()
        } else {
            format!("{}  ·  {}", ev.fmvp_name, ev.fmvp_team)
        }
        .as_str(),
    );
    let _ = ctx.ui_set_text(&format!("{base}.hero.fmvp_box.fmvp_stat"), &ev.fmvp_stat);
    set_champ_or_hide(
        ctx,
        &format!("{base}.hero.fmvp_box.champ_icon_slot.cicon"),
        &ev.fmvp_champ,
        48.0,
    );
    let _ = ctx.ui_set_text(
        &format!("{base}.hero.fmvp_box.fmvp_ch_lbl"),
        if ev.fmvp_champ.is_empty() { "" } else { "FMVP 招牌" },
    );

    // 4 张核心荣誉卡
    if is_ann {
        let _ = ctx.ui_set_text(&format!("{base}.c0.ttl"), "KPL 年度最佳选手 (POTY)");
        let _ = ctx.ui_set_text(
            &format!("{base}.c0.main"),
            &if ev.reg_mvp_name.is_empty() { "待揭晓".into() } else { format!("{}（{}）", ev.reg_mvp_name, ev.reg_mvp_team) },
        );
        let _ = ctx.ui_set_text(&format!("{base}.c0.sub"), &ev.reg_mvp_stat);
        set_logo_or_hide(ctx, &format!("{base}.c0.lslot.logo"), ev.reg_mvp_tid);

        let _ = ctx.ui_set_text(&format!("{base}.c1.ttl"), "KPL 年度最佳俱乐部");
        let _ = ctx.ui_set_text(
            &format!("{base}.c1.main"),
            if ev.darkhorse_team.is_empty() { "待揭晓" } else { &ev.darkhorse_team },
        );
        let _ = ctx.ui_set_text(&format!("{base}.c1.sub"), &ev.darkhorse_note);
        set_logo_or_hide(ctx, &format!("{base}.c1.lslot.logo"), ev.darkhorse_tid);

        let _ = ctx.ui_set_text(&format!("{base}.c2.ttl"), "KPL 年度最佳新秀");
        let _ = ctx.ui_set_text(
            &format!("{base}.c2.main"),
            &if ev.rookie_name.is_empty() { "待揭晓".into() } else { format!("{}（{}）", ev.rookie_name, ev.rookie_team) },
        );
        let _ = ctx.ui_set_text(&format!("{base}.c2.sub"), &ev.rookie_stat);
        set_logo_or_hide(ctx, &format!("{base}.c2.lslot.logo"), ev.rookie_tid);

        let _ = ctx.ui_set_text(&format!("{base}.c3.ttl"), "年度荣耀总览");
        let _ = ctx.ui_set_text(&format!("{base}.c3.main"), &format!("{} 年度总冠军 {}", ev.year, ev.champ_name));
        let _ = ctx.ui_set_text(&format!("{base}.c3.sub"), "点击下方「KPL 最佳阵容」查看全年综合 5 人年度一阵");
        set_logo_or_hide(ctx, &format!("{base}.c3.lslot.logo"), ev.champ_tid);
    } else {
        let _ = ctx.ui_set_text(&format!("{base}.c0.ttl"), "KPL 常规赛 MVP");
        let _ = ctx.ui_set_text(
            &format!("{base}.c0.main"),
            &if ev.reg_mvp_name.is_empty() { "尚未评选".into() } else { format!("{}（{}）", ev.reg_mvp_name, ev.reg_mvp_team) },
        );
        let c0_sub = if ev.reg_mvp_top3.is_empty() {
            ev.reg_mvp_stat.clone()
        } else {
            format!("{}\n{}", ev.reg_mvp_stat, ev.reg_mvp_top3)
        };
        let _ = ctx.ui_set_text(&format!("{base}.c0.sub"), &c0_sub);
        set_logo_or_hide(ctx, &format!("{base}.c0.lslot.logo"), ev.reg_mvp_tid);

        let _ = ctx.ui_set_text(&format!("{base}.c1.ttl"), "KPL 季后赛 MVP（全 15 场）");
        let _ = ctx.ui_set_text(
            &format!("{base}.c1.main"),
            &if ev.po_mvp_name.is_empty() { "待季后赛收官".into() } else { format!("{}（{}）", ev.po_mvp_name, ev.po_mvp_team) },
        );
        let _ = ctx.ui_set_text(&format!("{base}.c1.sub"), &ev.po_mvp_stat);
        set_logo_or_hide(ctx, &format!("{base}.c1.lslot.logo"), ev.po_mvp_tid);

        let _ = ctx.ui_set_text(&format!("{base}.c2.ttl"), "KPL 赛季最佳新秀");
        let _ = ctx.ui_set_text(
            &format!("{base}.c2.main"),
            &if ev.rookie_name.is_empty() { "待揭晓".into() } else { format!("{}（{}）", ev.rookie_name, ev.rookie_team) },
        );
        let _ = ctx.ui_set_text(&format!("{base}.c2.sub"), &ev.rookie_stat);
        set_logo_or_hide(ctx, &format!("{base}.c2.lslot.logo"), ev.rookie_tid);

        let _ = ctx.ui_set_text(&format!("{base}.c3.ttl"), "突破战队 & 最佳主教练");
        let coach_tag = if ev.coach_is_player { " ★玩家" } else { "" };
        let c3_main = if !ev.coach_name.is_empty() {
            format!("主教练 {}{}（{}）", ev.coach_name, coach_tag, ev.coach_team)
        } else {
            "待揭晓".into()
        };
        let c3_sub = if !ev.darkhorse_team.is_empty() {
            format!("黑马：{}（{}）", ev.darkhorse_team, ev.darkhorse_note)
        } else {
            ev.coach_note.clone()
        };
        let _ = ctx.ui_set_text(&format!("{base}.c3.main"), &c3_main);
        let _ = ctx.ui_set_text(&format!("{base}.c3.sub"), &c3_sub);
        set_logo_or_hide(ctx, &format!("{base}.c3.lslot.logo"), ev.coach_tid);
    }

    // 五大分路王 5 行
    for lane in 0..5 {
        let lp = format!("{base}.lk_box.lk{lane}");
        if let Some((_, name, tid, tname, tg, champ, sum)) =
            ev.lane_kings.iter().find(|x| x.0 == lane)
        {
            let _ = ctx.ui_set_text(&format!("{lp}.pname"), &format!("{}   ·   {} [{}组]", name, tname, tg));
            let _ = ctx.ui_set_text(&format!("{lp}.pstat"), sum);
            set_logo_or_hide(ctx, &format!("{lp}.lslot.logo"), *tid);
            set_champ_or_hide(ctx, &format!("{lp}.cslot.cicon"), champ, 36.0);
        } else {
            let _ = ctx.ui_set_text(&format!("{lp}.pname"), "本赛事无分路王记录");
            let _ = ctx.ui_set_text(&format!("{lp}.pstat"), "");
            set_logo_or_hide(ctx, &format!("{lp}.lslot.logo"), usize::MAX);
            set_champ_or_hide(ctx, &format!("{lp}.cslot.cicon"), "", 36.0);
        }
    }

    // KPL 最佳阵容 3×5 卡片
    for ti in 0..3usize {
        let tier = (ti + 1) as u8;
        for lane in 0..5usize {
            let cp = format!("{base}.ap_box.ap_{ti}_{lane}");
            if let Some((_, _, name, tid, tname, tg, sc, avg100, wr)) =
                ev.all_pro.iter().find(|x| x.0 == tier && x.1 == lane)
            {
                let _ = ctx.ui_set_text(&format!("{cp}.nm"), name);
                let _ = ctx.ui_set_text(&format!("{cp}.tm"), tname);
                let _ = ctx.ui_set_text(&format!("{cp}.tag"), &format!("[{tg}]"));
                let _ = ctx.ui_set_text(
                    &format!("{cp}.sc"),
                    &format!("均{:.2} · {}%胜 · {}分", *avg100 as f64 / 100.0, wr, sc),
                );
                set_logo_or_hide(ctx, &format!("{cp}.lslot.logo"), *tid);
            } else {
                let _ = ctx.ui_set_text(&format!("{cp}.nm"), "-");
                let _ = ctx.ui_set_text(&format!("{cp}.tm"), "");
                let _ = ctx.ui_set_text(&format!("{cp}.tag"), "");
                let _ = ctx.ui_set_text(&format!("{cp}.sc"), "");
                set_logo_or_hide(ctx, &format!("{cp}.lslot.logo"), usize::MAX);
            }
        }
    }
}
