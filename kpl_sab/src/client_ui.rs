use crate::*;

// ======================= 客户端：完整 16 场季后赛面板 =======================
//
// 原生联赛页的 `#league_playoff` 只有 8 个卡位（引擎每个 LeagueCompetition
// 固定 8 个季后赛槽），而本 mod 的 16 场分在 S/A 两个容器里，所以原生页和
// 日历最多只显示一半。这里在底部栏加一个「季后赛」按钮，展开一个照原版对
// 阵卡样式（327×107 深色圆角卡、40px 队徽槽、队名 + 比分、分隔线）排版
// 的完整 16 场面板，数据全部来自服务端落盘的 `kpl_po_board`。
//
// 纯客户端只读：不写存档、不改比赛记录，因此不影响判定。


pub(crate) const PO_BTN_PATH: &str = "main.bottom.po_btn";
pub(crate) const PO_UI_PATH: &str = "main.po_ui";

/// 底部栏按钮。位置必须避开原版两组控件：
///   左侧：撤销/重做 0-96、「全部标为已读」111-487
///   中间：时钟 680-960（anchor 0.5，中心 820）
///   右侧：关闭转会期 / 跳过休整 / 结束教程 都是右锚定 1231-1404，Proceed 1429+
/// 原来放在 1111-1223，和右锚定的「关闭转会期」只差 8px，转会期看着挤在一起。
/// 改放到「全部标为已读」与时钟之间的空档（500-640），两边各留 13 / 20px。
pub(crate) const PO_BTN_SRC: &str = r#"
po_btn:color_icon_button {
  @"asset/base/style/main#secondary_button";
  x: 500px;
  y: 0px;
  width: 140px;
  height: 40px;
  text: {
    text: "综合赛制";
    font: "asset/base/font/set/bold";
    size: 16;
    align_x: Center;
    align_y: Center;
  }
}
"#;

/// 面板根节点 + 全屏遮罩。
///
/// 遮罩照原版 `academy.ui` 的 `#academy_popup_layer > #fade:color_icon_button`
/// 写法：铺满 100%×100%、半透明深色、点一下就关面板。
/// 这样「关不掉」在物理上不可能 —— 即使那个 40×40 的 × 按钮因为任何原因绑不上，
/// 玩家点屏幕任意位置都能退出，不会被卡死在面板里。
/// 根节点 + 全屏遮罩 + **存活探针**。
///
/// ⚠️ `#fade` 必须**声明在外壳之前**：兄弟节点靠声明顺序分层，排在面板后面
/// 的遮罩会盖住面板、吞掉所有点击。所以遮罩不能拆成单独的源去「补建」——
/// 补建时它是后追加的，一定会跑到面板上面。整棵树被换掉时由 `#alive`
/// 探针触发整树重建，而不是单补遮罩。
pub(crate) const PO_ROOT_SRC: &str = r#"
po_ui:empty {
  width: 100%;
  height: 100%;
  z: 2000;
  visible: false;

  #fade:color_icon_button {
    width: 100%;
    height: 100%;
    btn: {
      color: #07080b99;
    }
  }
}
"#;

/// 作废 `prefix` 及其所有子路径下的绑定记录。
///
/// 我们每次重建一棵子树（外壳 / header），里面的节点就是**新对象**，旧 handler
/// 已经随旧节点一起没了。但新节点的路径**立刻又存在**，所以单靠「路径还在不在」
/// 判断会把旧记录当成有效、永远不再重绑。只要是我们自己重建的子树，就把它名下
/// 的记录全删掉，逼下一帧重新绑。
pub(crate) fn po_unbind_under(st: &Arc<Mutex<PoState>>, prefix: &str) {
    let mut s = st.lock().unwrap();
    let owned = format!("{prefix}.");
    s.bound.retain(|p| p != prefix && !p.starts_with(&owned));
}

/// 根节点是否被引擎换成了新对象（导致它名下的 handler 全部失效）。
///
/// 判据只有一条**明确的正面证据**：我们上一帧确实把根节点设成「可见」，
/// 这一帧却读回 `Some(false)`。新节点会回到 `PO_ROOT_SRC` 里的默认
/// `visible: false`，所以这个组合只可能意味着「对象换了」。
///
/// **绝不能放宽成 `!= Some(true)`**：`None` 表示节点根本不存在（那是另一条
/// 重建路径，由 `ui_exists` 负责），而 `Some(false)` 也可能是引擎在别的时机
/// 自己改过可见性。把这两者都判成「被换掉」会导致每帧清空绑定、重绑，
/// 面板闪烁且日志刷屏 —— 比原故障更糟。
///
/// 抽成纯函数是为了能真的跑测试：`ui_visible` 需要活的 host，测不了。
pub(crate) fn po_root_was_swapped(observed: Option<bool>) -> bool {
    observed == Some(false)
}

/// 面板外壳：和原生 `rank` 页同尺寸（1600×968 居中），背板用原版
/// `#161721` + 12 圆角。
///
/// ⚠️ **不要给外壳或页面写 `z:`**。原版所有弹窗（`academy.ui` 的
/// `#academy_popup_layer`、`facility.ui` 的 `#popup_layer`）都只在**弹窗层根
/// 节点**上写一次 `z`，里面的 `#fade` 和 `#popup` 一律不写 —— 父子之间的
/// 前后关系靠**子节点声明顺序**（`#fade` 在前，`#popup` 在后）。
/// 实测：给外壳加 `z: 2001` 后，所有节点都建出来了（日志 shell=1 header=1
/// sab=1 an=1 bound=5），但屏幕上只有一个面板框、里面什么都没有。
///
/// 说明只能写在 Rust 的 `///` 里 —— `.ui` 源**不支持 `//` 注释**，写进去会让
/// 整个节点解析失败（实测：shell=0，屏幕上只剩一层变暗的遮罩）。
pub(crate) const PO_SHELL_SRC: &str = r#"
panel:color {
  x: 32px;
  y: 24px;
  width: 1600px;
  height: 968px;
  color: #161721ff;
  rounding: Uniform { rounding: 12; }
}
"#;

/// 积分榜页面外壳：一条表头 + 一个 `scroll_view`。
/// `scroll_view` 的写法照原版 `ui/layout/finance.ui` 的 `#list:scroll_view`：
/// 内容容器 `#contents` 固定宽、高度按行数算，引擎据此画滚动条。
pub(crate) fn an_page_src() -> String {
    format!(
        r#"
#an:empty {{
  x: 16px;
  y: 80px;
  width: 1568px;
  height: 872px;
  visible: false;

  #colhead:empty {{
    x: 0px;
    y: 0px;
    width: 780px;
    height: 24px;

    #hrank:label {{
      @"asset/base/style/main#label";
      x: 8px;
      width: 56px;
      height: 24px;
      size: 12;
      color: #5d6473ff;
      align_x: Right;
      align_y: Center;
      text: "名次";
    }}
    #hteam:label {{
      @"asset/base/style/main#label";
      x: 118px;
      width: 300px;
      height: 24px;
      size: 12;
      color: #5d6473ff;
      align_x: Left;
      align_y: Center;
      text: "队伍";
    }}
    #hregion:label {{
      @"asset/base/style/main#label";
      x: 424px;
      width: 60px;
      height: 24px;
      size: 12;
      color: #5d6473ff;
      align_x: Center;
      align_y: Center;
      text: "赛区";
    }}
    #hdetail:label {{
      @"asset/base/style/main#label";
      x: 492px;
      width: 180px;
      height: 24px;
      size: 12;
      color: #5d6473ff;
      align_x: Left;
      align_y: Center;
      text: "春 / 挑 / 夏";
    }}
    #htotal:label {{
      @"asset/base/style/main#label";
      anchor_x: 1;
      pivot_x: 1;
      x: -12px;
      width: 80px;
      height: 24px;
      size: 12;
      color: #5d6473ff;
      align_x: Right;
      align_y: Center;
      text: "总分";
    }}
  }}

  #list:scroll_view {{
    x: 0px;
    y: 28px;
    width: 780px;
    height: 820px;

    speed: 100;

    bar_width: 6;
    bar: {{
      source: "asset/base/sprite/white";
      color: #37d5b3ff;
      hover: {{ color: #ecfbf8ff; }}
    }}
    back: {{
      source: "asset/base/sprite/white";
      color: #2a2c38ff;
    }}

    #contents:empty {{
      width: 760px;
      height: {contents_h}px;

      child_type: TopToBottom {{
        spacing: 0px;
      }}
    }}
  }}

  #empty_hint:label {{
    @"asset/base/style/main#label";
    x: 8px;
    y: 40px;
    width: 700px;
    height: 24px;
    size: 14;
    color: #8a93a6ff;
    align_x: Left;
    align_y: Center;
    text: "年总积分榜尚未生成（各赛区季后赛打完后出现）";
  }}

  #legend:label {{
    @"asset/base/style/main#label";
    x: 800px;
    y: 28px;
    width: 740px;
    height: {legend_h}px;
    size: 13;
    color: #8a93a6ff;
    align_x: Left;
    align_y: Top;
    text: "";
  }}

  #qual:empty {{
    x: 800px;
    y: 270px;
    width: 740px;
    height: 488px;

    #qhead:label {{
      @"asset/base/style/main#bold_label";
      x: 0px;
      y: 0px;
      width: 740px;
      height: 24px;
      size: 15;
      color: #f4fffcff;
      align_x: Left;
      align_y: Center;
      text: "年总资格赛（擂台赛）";
    }}

    #mtitle:label {{
      @"asset/base/style/main#label";
      x: 0px;
      y: 28px;
      width: 360px;
      height: 20px;
      size: 14;
      color: #37d5b3ff;
      align_x: Left;
      align_y: Center;
      text: "大师组";
    }}

    #etitle:label {{
      @"asset/base/style/main#label";
      x: 380px;
      y: 28px;
      width: 360px;
      height: 20px;
      size: 14;
      color: #37d5b3ff;
      align_x: Left;
      align_y: Center;
      text: "精英组";
    }}

    #mcols:label {{
      @"asset/base/style/main#label";
      x: 0px;
      y: 220px;
      width: 360px;
      height: 18px;
      size: 12;
      color: #6f7b8cff;
      align_x: Left;
      align_y: Center;
      text: "大场      小分";
    }}

    #brk:empty {{
      x: 0px;
      y: 244px;
      width: 740px;
      height: 244px;

      #bhead:label {{
        @"asset/base/style/main#bold_label";
        x: 0px;
        y: 0px;
        width: 740px;
        height: 22px;
        size: 15;
        color: #f4fffcff;
        align_x: Left;
        align_y: Center;
        text: "年总突围赛（单败 BO7）";
        ignore_event: true;
      }}

      #bhint:label {{
        @"asset/base/style/main#label";
        x: 0px;
        y: 24px;
        width: 740px;
        height: 18px;
        size: 12;
        color: #8a93a6ff;
        align_x: Left;
        align_y: Center;
        text: "";
        ignore_event: true;
      }}

      #brow0:empty {{
        x: 0px;
        y: 50px;
        width: 740px;
        height: 30px;
        #bdate0:label {{
          @"asset/base/style/main#label";
          x: 0px; width: 110px; height: 30px;
          size: 13; color: #6f7b8cff;
          align_x: Left; align_y: Center; text: "";
          ignore_event: true;
        }}
        #bteam0a:label {{
          @"asset/base/style/main#label";
          x: 118px; width: 210px; height: 30px;
          size: 15; color: #e8eef6ff;
          align_x: Left; align_y: Center; text: "";
          ignore_event: true;
        }}
        #bscore0:label {{
          @"asset/base/style/main#label";
          x: 330px; width: 70px; height: 30px;
          size: 15; color: #37d5b3ff;
          align_x: Center; align_y: Center; text: "vs";
          ignore_event: true;
        }}
        #bteam0b:label {{
          @"asset/base/style/main#label";
          x: 404px; width: 210px; height: 30px;
          size: 15; color: #e8eef6ff;
          align_x: Right; align_y: Center; text: "";
          ignore_event: true;
        }}
      }}

      #brow1:empty {{
        x: 0px;
        y: 80px;
        width: 740px;
        height: 30px;
        #bdate1:label {{
          @"asset/base/style/main#label";
          x: 0px; width: 110px; height: 30px;
          size: 13; color: #6f7b8cff;
          align_x: Left; align_y: Center; text: "";
          ignore_event: true;
        }}
        #bteam1a:label {{
          @"asset/base/style/main#label";
          x: 118px; width: 210px; height: 30px;
          size: 15; color: #e8eef6ff;
          align_x: Left; align_y: Center; text: "";
          ignore_event: true;
        }}
        #bscore1:label {{
          @"asset/base/style/main#label";
          x: 330px; width: 70px; height: 30px;
          size: 15; color: #37d5b3ff;
          align_x: Center; align_y: Center; text: "vs";
          ignore_event: true;
        }}
        #bteam1b:label {{
          @"asset/base/style/main#label";
          x: 404px; width: 210px; height: 30px;
          size: 15; color: #e8eef6ff;
          align_x: Right; align_y: Center; text: "";
          ignore_event: true;
        }}
      }}

      #brow2:empty {{
        x: 0px;
        y: 110px;
        width: 740px;
        height: 30px;
        #bdate2:label {{
          @"asset/base/style/main#label";
          x: 0px; width: 110px; height: 30px;
          size: 13; color: #6f7b8cff;
          align_x: Left; align_y: Center; text: "";
          ignore_event: true;
        }}
        #bteam2a:label {{
          @"asset/base/style/main#label";
          x: 118px; width: 210px; height: 30px;
          size: 15; color: #e8eef6ff;
          align_x: Left; align_y: Center; text: "";
          ignore_event: true;
        }}
        #bscore2:label {{
          @"asset/base/style/main#label";
          x: 330px; width: 70px; height: 30px;
          size: 15; color: #37d5b3ff;
          align_x: Center; align_y: Center; text: "vs";
          ignore_event: true;
        }}
        #bteam2b:label {{
          @"asset/base/style/main#label";
          x: 404px; width: 210px; height: 30px;
          size: 15; color: #e8eef6ff;
          align_x: Right; align_y: Center; text: "";
          ignore_event: true;
        }}
      }}

      #bpick:label {{
        @"asset/base/style/main#label";
        x: 0px;
        y: 146px;
        width: 740px;
        height: 18px;
        size: 12;
        color: #ffd76aff;
        align_x: Left;
        align_y: Center;
        text: "";
        ignore_event: true;
      }}

      #bchoose:label {{
        @"asset/base/style/main#label";
        x: 0px;
        y: 168px;
        width: 740px;
        height: 16px;
        size: 11;
        color: #8a93a6ff;
        align_x: Left;
        align_y: Center;
        text: "";
        ignore_event: true;
      }}

      #bopt0:color_icon_button {{
        @"asset/base/style/main#secondary_button";
        x: 0px; y: 188px; width: 178px; height: 34px;
        text: {{ text: ""; font: "asset/base/font/set/bold"; size: 13;
                 align_x: Center; align_y: Center; }}
      }}
      #bopt1:color_icon_button {{
        @"asset/base/style/main#secondary_button";
        x: 187px; y: 188px; width: 178px; height: 34px;
        text: {{ text: ""; font: "asset/base/font/set/bold"; size: 13;
                 align_x: Center; align_y: Center; }}
      }}
      #bopt2:color_icon_button {{
        @"asset/base/style/main#secondary_button";
        x: 374px; y: 188px; width: 178px; height: 34px;
        text: {{ text: ""; font: "asset/base/font/set/bold"; size: 13;
                 align_x: Center; align_y: Center; }}
      }}
      #bopt3:color_icon_button {{
        @"asset/base/style/main#secondary_button";
        x: 561px; y: 188px; width: 178px; height: 34px;
        text: {{ text: ""; font: "asset/base/font/set/bold"; size: 13;
                 align_x: Center; align_y: Center; }}
      }}

      #bdone:label {{
        @"asset/base/style/main#label";
        x: 0px;
        y: 226px;
        width: 740px;
        height: 18px;
        size: 12;
        color: #8a93a6ff;
        align_x: Left;
        align_y: Center;
        text: "";
        ignore_event: true;
      }}
    }}
  }}
}}
"#,
        contents_h = (AN_MAX_ROWS as i32) * AN_ROW_H,
        // 右栏自上而下的分块，全部落在 `#an`（高 872）之内：
        //   legend(28..258) → qual(270..700) → 其中行区(0..218) / mcols(220) / brk(244..424)
        //
        // ⚠️ 2026-11-27 之前的布局是 `#qual y:430 h:400` + `#mcols y:472` + `#brk y:500`：
        // mcols 和 brk 都在父节点 400 高之外（各自绝对 y 1006 / 1034），落在面板底部
        // 992 之下、屏幕 1080 之外 —— 面板上根本看不见。`#mcols` 这一处从 1.6.34
        // 就错了（我从已装 DLL 里还原过旧源码确认），突围赛区块是我照抄了同一个坐标。
        legend_h = 230
    )
}

/// 积分榜最多显示多少行（内容容器高度按它算；行数少时引擎自动不显示滚动条）。
pub(crate) const AN_MAX_ROWS: usize = 64;

/// 季后赛对阵页的卡片数（固定 16 场）。
pub(crate) const PO_ROWS: usize = 16;


// ============================ 年总积分榜（面板左页） ============================
//
// 34~50 支队，一屏放不下，用原版 `scroll_view` 节点（`ui/layout/finance.ui` 里
// `#list:scroll_view` 就是这个写法）。内容容器 `#contents` 的高度按行数算，
// 滚动条由引擎自己画。
pub(crate) const AN_TAG_PATH: &str = "main.po_ui.panel.header.an_tab";
pub(crate) const AN_TAG_PO_PATH: &str = "main.po_ui.panel.header.po_tab";

/// 一行的高度（px）。队徽 32 + 上下留白。
pub(crate) const AN_ROW_H: i32 = 44;

/// 资格赛两块小榜各 6 行。
pub(crate) const QUAL_ROWS: usize = 6;

/// 资格赛一格：`名次 队名 胜-负 小局`。左右两栏各 6 个。
/// `col` = 0 大师组（左栏）/ 1 精英组（右栏）。
pub(crate) fn qual_row_src(col: usize, idx: usize) -> String {
    let x0 = if col == 0 { 0 } else { 380 };
    let tag = if col == 0 { "m" } else { "e" };
    // 两列宽 360：名次 30 + 队名 200 + 大场 60 + 小分 60（贴右）。
    format!(
        r#"
#q{tag}{idx}:empty {{
  x: {x0}px;
  y: {y}px;
  width: 360px;
  height: 26px;

  #q{tag}rank{idx}:label {{
    @"asset/base/style/main#label";
    x: 0px;
    width: 32px;
    height: 26px;
    size: 16;
    color: #8a93a6ff;
    align_x: Right;
    align_y: Center;
    text: "";
    ignore_event: true;
  }}

  #q{tag}name{idx}:label {{
    @"asset/base/style/main#label";
    x: 42px;
    width: 190px;
    height: 26px;
    size: 16;
    color: #e8eef6ff;
    align_x: Left;
    align_y: Center;
    text: "";
    ignore_event: true;
  }}

  #q{tag}pts{idx}:label {{
    @"asset/base/style/main#label";
    x: 240px;
    width: 54px;
    height: 26px;
    size: 16;
    color: #37d5b3ff;
    align_x: Right;
    align_y: Center;
    text: "";
    ignore_event: true;
  }}

  #q{tag}diff{idx}:label {{
    @"asset/base/style/main#label";
    x: 300px;
    width: 56px;
    height: 26px;
    size: 16;
    color: #ffd76aff;
    align_x: Right;
    align_y: Center;
    text: "";
    ignore_event: true;
  }}
}}
"#,
        y = 52 + idx * 28
    )
}

/// 积分榜一行：名次 / 队徽 / 队名 / 总分 / 春·挑·夏 / 赛区。
pub(crate) fn an_row_src(idx: usize) -> String {
    let y = 0; // 行在 #contents 里由 TopToBottom 排布，不用自己算 y
    let _ = y;
    format!(
        r#"
#row{idx}:empty {{
  width: 760px;
  height: {AN_ROW_H}px;

  #rank:label {{
    @"asset/base/style/main#label";
    x: 8px;
    width: 56px;
    height: {AN_ROW_H}px;
    size: 16;
    color: #8a93a6ff;
    align_x: Right;
    align_y: Center;
    text: "";
  }}

  #logo_slot:color {{
    x: 76px;
    anchor_y: 0.5;
    pivot_y: 0.5;
    width: 32px;
    height: 32px;
    color: #161721ff;
    rounding: Uniform {{ rounding: 8; }}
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

  #name:label {{
    @"asset/base/style/main#label";
    x: 118px;
    width: 300px;
    height: {AN_ROW_H}px;
    size: 16;
    color: #e8e8e8ff;
    align_x: Left;
    align_y: Center;
    text: "";
  }}

  #region:label {{
    @"asset/base/style/main#label";
    x: 424px;
    width: 60px;
    height: {AN_ROW_H}px;
    size: 13;
    color: #8a93a6ff;
    align_x: Center;
    align_y: Center;
    text: "";
  }}

  #detail:label {{
    @"asset/base/style/main#label";
    x: 492px;
    width: 180px;
    height: {AN_ROW_H}px;
    size: 13;
    color: #8a93a6ff;
    align_x: Left;
    align_y: Center;
    text: "";
  }}

  #total:label {{
    @"asset/base/style/main#bold_label";
    anchor_x: 1;
    pivot_x: 1;
    x: -12px;
    width: 80px;
    height: {AN_ROW_H}px;
    size: 20;
    color: #37d5b3ff;
    align_x: Right;
    align_y: Center;
    text: "";
  }}
}}
"#
    )
}

// ============================ 常规赛 SAB 三组积分（面板第一页） ============================
//
// 每组固定 6 支真队（挂名队不进季后赛、也不进这张表），所以不需要滚动：
// 三列并排，46 行高，一屏放得下。
pub(crate) const SAB_TAG_PATH: &str = "main.po_ui.panel.header.sab_tab";

/// 每组一列（3 列 × 6 行）。页宽 1568，三列 500 + 两道 16 间隙 + 左右各 20
/// = 1552，右边还余 16px。
pub(crate) const SAB_COL_W: i32 = 500;
pub(crate) const SAB_COL_GAP: i32 = 16;
pub(crate) const SAB_COL_X0: i32 = 20;
pub(crate) const SAB_ROW_H: i32 = 46;

/// SAB 页的总行数 = 3 组 × 6 支真队（挂名队不进榜，每组固定 6 行）。
pub(crate) const SAB_TOTAL_ROWS: usize = 18;

/// 一行：组内名次 / 队徽 / 队名 / 胜负 / 小局。
///
/// 行直接挂在 `.sab` 下（没有 `child_type`），所以位置由自己算：
/// idx 0..17 里 col = idx/6、row = idx%6。
pub(crate) fn sab_row_src(idx: usize) -> String {
    let col = idx / 6;
    let row = idx % 6;
    let x = SAB_COL_X0 + (SAB_COL_W + SAB_COL_GAP) * col as i32;
    let y = 34 + SAB_ROW_H * row as i32;
    format!(
        r#"
#srow{idx}:empty {{
  x: {x}px;
  y: {y}px;
  width: {SAB_COL_W}px;
  height: {SAB_ROW_H}px;

  #rank:label {{
    @"asset/base/style/main#label";
    x: 0px;
    width: 32px;
    height: {SAB_ROW_H}px;
    size: 15;
    color: #8a93a6ff;
    align_x: Right;
    align_y: Center;
    text: "";
  }}

  #logo_slot:color {{
    x: 44px;
    anchor_y: 0.5;
    pivot_y: 0.5;
    width: 32px;
    height: 32px;
    color: #161721ff;
    rounding: Uniform {{ rounding: 8; }}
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

  #name:label {{
    @"asset/base/style/main#label";
    x: 86px;
    width: 230px;
    height: {SAB_ROW_H}px;
    size: 15;
    color: #e8e8e8ff;
    align_x: Left;
    align_y: Center;
    text: "";
  }}

  #wl:label {{
    @"asset/base/style/main#bold_label";
    x: 320px;
    width: 76px;
    height: {SAB_ROW_H}px;
    size: 15;
    color: #e8e8e8ff;
    align_x: Center;
    align_y: Center;
    text: "";
  }}

  #set:label {{
    @"asset/base/style/main#label";
    x: 400px;
    width: 92px;
    height: {SAB_ROW_H}px;
    size: 13;
    color: #8a93a6ff;
    align_x: Right;
    align_y: Center;
    text: "";
  }}
}}
"#
    )
}

/// 一整页：三列（S / A / B），每列一个组头 + 6 行占位。
/// 行为静态的 6 行 × 3 组，行内容由 `po_redraw_sab` 每帧填。
pub(crate) fn sab_page_src() -> String {
    let mut s = String::from(
        r#"
#sab:empty {
  x: 16px;
  y: 80px;
  width: 1568px;
  height: 872px;
  visible: false;
"#,
    );
    // 三列的列头（组名 + 胜/负 小局图例）
    for (i, tag) in ["S", "A", "B"].iter().enumerate() {
        let x = SAB_COL_X0 + (SAB_COL_W + SAB_COL_GAP) * i as i32;
        s.push_str(&format!(
            r#"
  #colhead{i}:empty {{
    x: {x}px;
    y: 0px;
    width: {SAB_COL_W}px;
    height: 26px;

    #gname:label {{
      @"asset/base/style/main#bold_label";
      x: 0px;
      width: 96px;
      height: 26px;
      size: 17;
      color: #37d5b3ff;
      align_x: Left;
      align_y: Center;
      text: "{tag} 组";
    }}
    #ghwl:label {{
      @"asset/base/style/main#label";
      x: 320px;
      width: 76px;
      height: 26px;
      size: 12;
      color: #5d6473ff;
      align_x: Center;
      align_y: Center;
      text: "胜-负";
    }}
    #ghset:label {{
      @"asset/base/style/main#label";
      x: 400px;
      width: 92px;
      height: 26px;
      size: 12;
      color: #5d6473ff;
      align_x: Right;
      align_y: Center;
      text: "小局";
    }}
  }}
"#
        ));
    }
    s.push_str("}\n");
    s
}

///   327×107 深色卡（#1d1f2c，12 圆角），上下两行各 53px：
///   40×40 队徽槽 + 队名 + 右对齐比分，中间 1px 分隔线。
/// 卡片顶部各多一行小字（轮次 + 日期），所以整卡高 134px。
/// 布局照原版对阵页：4 列 × 4 行，列 = 轮次推进（R1 → R2 → R3/R4 → 决赛周），
/// 行 = 当轮第几场。
pub(crate) fn po_row_src(slot: usize) -> String {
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

pub(crate) const ROT_TAG_PATH: &str = "main.po_ui.panel.header.rot_tab";
pub(crate) const ROT_PLAYER_SLOTS: usize = 12;
pub(crate) const ROT_D8_SLOTS: usize = 8;

pub(crate) fn po_header_src() -> String {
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
    width: 240px;
    height: 32px;
    size: 23;
    color: #ffffffff;
    align_x: Left;
    align_y: Center;
    text: "KPL 综合赛制";
    ignore_event: true;
  }

  #sub:label {
    @"asset/base/style/main#label";
    x: 34px;
    y: 56px;
    width: 1120px;
    height: 16px;
    size: 11;
    color: #8a93a6ff;
    align_x: Left;
    align_y: Center;
    text: "";
    ignore_event: true;
  }

  #sab_tab:color_icon_button {
    @"asset/base/style/main#secondary_button";
    x: 310px;
    y: 14px;
    width: 148px;
    height: 40px;
    text: {
      text: "常规赛 SAB";
      font: "asset/base/font/set/bold";
      size: 15;
      align_x: Center;
      align_y: Center;
    }
  }

  #an_tab:color_icon_button {
    @"asset/base/style/main#secondary_button";
    x: 466px;
    y: 14px;
    width: 148px;
    height: 40px;
    text: {
      text: "年总积分榜";
      font: "asset/base/font/set/bold";
      size: 15;
      align_x: Center;
      align_y: Center;
    }
  }

  #po_tab:color_icon_button {
    @"asset/base/style/main#secondary_button";
    x: 622px;
    y: 14px;
    width: 148px;
    height: 40px;
    text: {
      text: "季后赛对阵";
      font: "asset/base/font/set/bold";
      size: 15;
      align_x: Center;
      align_y: Center;
    }
  }

  #rot_tab:color_icon_button {
    @"asset/base/style/main#secondary_button";
    x: 778px;
    y: 14px;
    width: 152px;
    height: 40px;
    text: {
      text: "年总大名单";
      font: "asset/base/font/set/bold";
      size: 15;
      align_x: Center;
      align_y: Center;
    }
  }

  #hon_tab:color_icon_button {
    @"asset/base/style/main#secondary_button";
    x: 938px;
    y: 14px;
    width: 148px;
    height: 40px;
    text: {
      text: "荣誉殿堂";
      font: "asset/base/font/set/bold";
      size: 15;
      align_x: Center;
      align_y: Center;
    }
  }

  #state:label {
    @"asset/base/style/main#label";
    anchor_x: 1;
    pivot_x: 1;
    x: -80px;
    y: 14px;
    width: 300px;
    height: 40px;
    size: 14;
    color: #8a93a6ff;
    align_x: Right;
    align_y: Center;
    text: "";
    ignore_event: true;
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

/// 一条换人对调明细：用于 BP 开场 KPL 大师轮换转播横幅。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RotSwapPair {
    pub(crate) out_name: String,
    pub(crate) in_name: String,
    /// 本局是否是该替补选手在本场 BO5 的首次登场（点亮对应灯珠并标 NEW）。
    pub(crate) is_debut: bool,
}

/// 一张 KPL 大师轮换转播横幅动画卡片。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RotBroadcastCard {
    pub(crate) team_name: String,
    pub(crate) is_opponent: bool,
    pub(crate) is_blue_side: bool,
    pub(crate) set_no: usize,
    pub(crate) swaps: Vec<RotSwapPair>,
    /// 锁定大名单（通常 7 人）每位成员的状态：0 = 未登场，1 = 此前已登场，2 = 本局首次登场（脉冲点亮）。
    pub(crate) dot_states: Vec<u8>,
}

/// 选手首发页排入待登场替补时的 0.9s 青金扫光 + 灯珠点亮即时反馈。
#[derive(Clone, Debug)]
pub(crate) struct LineupPulseAnim {
    pub(crate) elapsed_us: u64,
    pub(crate) dot_states: Vec<u8>,
    pub(crate) debut_name: String,
    pub(crate) anchor_rect: Option<(f32, f32, f32, f32)>,
}

#[derive(Default)]
pub(crate) struct PoState {
    pub(crate) in_game: bool,
    pub(crate) open: bool,
    pub(crate) frames: u64,
    pub(crate) rows: usize,
    pub(crate) dirty: bool,
    pub(crate) fail: u32,
    pub(crate) handlers: bool,
    /// 底部按钮这棵节点绑过 handler 了没有。节点被引擎重建（`ui_exists`
    /// 变 false）就要复位，否则那次重建后按钮是死的。
    pub(crate) btn_bound: bool,
    /// 诊断用：底部按钮被重建并重新绑定了几次、handler 真被触发了几次。
    /// 「按钮点不开」时看这两个数就能分清是「没绑上」还是「绑上了但被抵消」。
    pub(crate) btn_binds: u32,
    pub(crate) clicks: u32,
    /// 诊断：事件递到 handler 的次数（**去重之前**）。和 `clicks` 对比可区分
    /// 「事件没到」与「到了被去重吞掉」——前者是绑定层坏了，后者是去重阈值问题。
    pub(crate) events: u32,
    /// 诊断：检测到面板子树从「不在」被我们重建了几次。
    /// 引擎在运行中重建 UI 时 `po_ui` / `panel` 会短暂消失；重建后各项计数
    /// （rows/an_rows/sab_rows）又回到原值，所以 120 帧一次的状态指纹看不见它。
    /// 单靠这个计数器才能知道到底发生过没有。
    pub(crate) rebuilds: u32,
    /// 上一帧我们是否成功把根节点设成「可见」。
    /// 用来做「节点被换掉」的免费探针，见 `po_ensure_ui` 里 `alive` 那段：
    /// 只有我们确实设过可见性，读回 false 才算异常；否则刚建出来那帧会误判。
    pub(crate) visible_set: bool,
    /// 诊断：靠「可见性读回来对不上」抓到节点被替换的次数。
    /// 和 `rebuilds`（靠节点消失抓到）互补 —— 路径还在、对象被换的情况只有这里能看见。
    pub(crate) swapped: u32,
    /// 当前页：0 = 常规赛 SAB，1 = 年总积分榜，2 = 季后赛对阵。
    pub(crate) page: u8,
    /// 积分榜已经建了多少行（逐帧增量建，和 `rows` 同一套做法）。
    pub(crate) an_rows: usize,
    /// SAB 页的 18 行建过没有。
    pub(crate) sab_rows: usize,
    /// 三个页签绑过没有。
    pub(crate) tabs_bound: bool,
    /// 已经绑过 handler 的节点路径。**按节点**记，不是按整块 UI 记：
    /// 某个按钮被引擎重建时只掉它自己那一条，其余绑定不受影响。
    pub(crate) bound: HashSet<String>,
    /// 上一次写进日志/存档的面板状态指纹。只在状态变化时落盘，避免每帧刷盘。
    pub(crate) last_diag: String,
    /// 玩家手动点过页签没有。没点过时每次打开面板按赛季阶段自动选默认页
    /// （常规赛 → SAB，季后赛 → 对阵），点过之后尊重玩家的选择。
    pub(crate) page_touched: bool,
    /// 最近一次「突围赛挑对手」被服务端拒绝的理由（空 = 没有）。
    /// 只在收到 `kpl.breaker.ack` 时清空、收到 Pick 回执时更新。
    pub(crate) brk_msg: String,
    /// 已经发出去但还没被回执消掉的挑选次数。发送按钮连点两次不该发两条命令：
    /// 服务端会把第二条判成「这支队已经挑过了」并拒绝，面板就闪一下红字。
    pub(crate) brk_pending: u8,
    /// 4 个挑人按钮当前各自对应的 team id（`po_redraw_breaker` 填，
    /// `po_bind_pick` 的闭包在点击时现读）。空 = 该格不显示。
    pub(crate) brk_btn_teams: Vec<usize>,
    /// 年总大名单页（page == 3）已建好的左栏选手槽与右栏直进队槽计数。
    pub(crate) rot_p_rows: usize,
    pub(crate) rot_d_rows: usize,
    /// 年总大名单页左栏 12 个按钮当前对应的 athlete_id。
    pub(crate) rot_btn_aids: Vec<usize>,
    pub(crate) rot_pending: u8,
    pub(crate) rot_msg: String,
    /// 荣誉殿堂页（page == 4）已建好的历届荣誉行计数、视图模式（0=五大分路王 / 1=最佳阵容）与当前选中事件。
    pub(crate) hon_hist_rows: usize,
    pub(crate) hon_mode: u8,
    pub(crate) hon_sel_id: String,
    pub(crate) hon_hist_ids: Vec<String>,
    /// 「KPL 颁奖盛典」全屏交互动画与邀请函运行态。
    pub(crate) gala: GalaRuntime,
    /// 首发页（Lineup）上一帧剩余待登场人数（用于检测“玩家刚把待登场替补排入首发”触发点亮反馈）。
    pub(crate) lineup_last_match: Option<(usize, usize)>,
    pub(crate) lineup_prev_rem: Option<usize>,
    pub(crate) lineup_pulse: Option<LineupPulseAnim>,
    /// BP 转播动画：已触发过播报的 `(match_id, set_index)` 签名，避免同一小局重复入队。
    pub(crate) bcast_last_sig: String,
    pub(crate) bcast_queue: VecDeque<RotBroadcastCard>,
    pub(crate) bcast_elapsed_us: u64,
    pub(crate) bcast_enter_sfx: bool,
    pub(crate) bcast_dot_sfx: bool,
    /// 客户端队伍选手名映射缓存（按 `season_id` 自动失效），杜绝 `Lineup` / `Match` 每渲染帧全扫 1500 名 Athlete。
    pub(crate) client_rosters: HashMap<usize, Vec<(usize, String)>>,
    pub(crate) client_rosters_season: usize,
    /// 最近一次已应用到 UI 的页签编号（仅在切页 / 打开 / 子树新建时重刷可见性与标签样式）。
    pub(crate) applied_page: Option<u8>,
    /// 五页各自最近一次重绘的数据签名（数据未变时 60 帧周期刷新直接 0 UI FFI 跳过）。
    pub(crate) page_sigs: [String; 5],
    /// 顶栏季后赛状态文案最近一次渲染对应的 `kpl_po_board` 签名。
    pub(crate) header_po_sig: String,
    /// 原生 `rank.ui` 中国页当前显示的分组徽标文案缓存（无变化时 0 UI 写入）。
    pub(crate) rank_badge_text: String,
}

pub(crate) struct PoExt {
    pub(crate) st: Arc<Mutex<PoState>>,
    /// 正在跑 `po_tick` 的重入锁。**这台机器上实测踩过**：客户端里任何一次
    /// 卡死都会让整个游戏无响应。所以除了修掉具体原因，再加一层保险 ——
    /// 如果 host 在同一帧里重入了我们的 tick（或上一次 tick 因为 panic 没能
    /// 释放资源），这一帧直接跳过，绝不在互斥锁上无限等。
    pub(crate) busy: Arc<AtomicBool>,
}

impl StableExtension for PoExt {
    fn pre_update(&self, ctx: &mut StableClient<'_>, _dt: u64) {
        if self.busy.swap(true, Ordering::SeqCst) {
            return;
        }
        let st = self.st.clone();
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if ctx.scene_kind() == Some(SceneKindV1::InGame)
                && ctx.client_scene_kind() == Some(ClientSceneKindV1::Lineup)
            {
                po_tick_lineup(ctx, &st, false);
            }
        }));
        self.busy.store(false, Ordering::SeqCst);
    }

    fn post_update(&self, ctx: &mut StableClient<'_>, dt: u64) {
        // 已经在跑就不重入。
        if self.busy.swap(true, Ordering::SeqCst) {
            return;
        }
        // panic 不能穿过 FFI 边界，也不能让 `busy` 永远卡在 true。
        let st = self.st.clone();
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            po_tick(ctx, &st, dt);
            gala_tick(ctx, &st, dt);
        }));
        self.busy.store(false, Ordering::SeqCst);
    }

    fn post_render(&self, ctx: &mut StableClient<'_>) {
        if !ctx.can_draw() {
            return;
        }
        let st = self.st.clone();
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            po_render_rot_overlay(ctx, &st);
            gala_post_render(ctx, &st);
        }));
    }
}

pub(crate) fn po_tick(ctx: &mut StableClient<'_>, st: &Arc<Mutex<PoState>>, dt_micros: u64) {
    let scene = ctx.scene_kind();
    let in_game = scene == Some(SceneKindV1::InGame);
    {
        let mut s = st.lock().unwrap();
        s.frames = s.frames.wrapping_add(1);
        if !in_game {
            if s.in_game {
                s.in_game = false;
                s.open = false;
                s.rows = 0;
                s.dirty = false;
                s.fail = 0;
                // 重进游戏界面时 UI 是全新的，绑定状态与面板提示全部作废。
                s.handlers = false;
                s.btn_bound = false;
                s.tabs_bound = false;
                s.visible_set = false;
                s.page = 0;
                s.page_touched = false;
                s.an_rows = 0;
                s.sab_rows = 0;
                s.brk_msg.clear();
                s.brk_pending = 0;
                s.brk_btn_teams.clear();
                s.rot_p_rows = 0;
                s.rot_d_rows = 0;
                s.rot_btn_aids.clear();
                s.rot_pending = 0;
                s.rot_msg.clear();
                s.hon_hist_rows = 0;
                s.hon_mode = 0;
                s.hon_sel_id.clear();
                s.hon_hist_ids.clear();
                s.gala = GalaRuntime::default();
                s.lineup_last_match = None;
                s.lineup_prev_rem = None;
                s.lineup_pulse = None;
                s.bcast_last_sig.clear();
                s.bcast_queue.clear();
                s.bcast_elapsed_us = 0;
                s.bcast_enter_sfx = false;
                s.bcast_dot_sfx = false;
                s.bound.clear();
                s.client_rosters.clear();
                s.client_rosters_season = 0;
                s.applied_page = None;
                s.page_sigs = Default::default();
                s.header_po_sig.clear();
                s.rank_badge_text.clear();
            }
            return;
        }
        s.in_game = true;
    }

    // 服务端事件队列每帧统一抽干一次（含突围赛回执、年总 7 人大名单调整与 5Ban 切换回执）。
    po_drain_breaker_ack(ctx, st);

    let cscene = ctx.client_scene_kind();
    // ⚠️ 比赛首发页（Lineup）根节点是 `main`，没有 `main.bottom`！必须在 `main.bottom` 早退之前处理。
    if cscene == Some(ClientSceneKindV1::Lineup) {
        po_tick_lineup(ctx, st, true);
        po_advance_lineup_pulse(st, dt_micros);
    } else {
        let mut s = st.lock().unwrap();
        s.lineup_prev_rem = None;
        s.lineup_pulse = None;
    }

    // BP 界面（Match）：识别己方及 AI 对手的大师轮换换人并推进 2.8s 转播横幅时间轴。
    if cscene == Some(ClientSceneKindV1::Match) {
        po_tick_match_bcast(ctx, st, dt_micros);
    } else {
        let mut s = st.lock().unwrap();
        if !s.bcast_queue.is_empty() {
            s.bcast_queue.clear();
            s.bcast_elapsed_us = 0;
            s.bcast_enter_sfx = false;
            s.bcast_dot_sfx = false;
        }
    }

    if !ctx.ui_exists("main") || !ctx.ui_exists("main.bottom") {
        return;
    }
    // 比赛流程界面（BP、对局、赛后）会盖住管理 UI，按钮跟着原版底部栏一起藏。
    let in_match = matches!(
        cscene,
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
            s.visible_set = false;
            s.applied_page = None;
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
    if ctx.key_pressed("Home") && !st.lock().unwrap().gala.active {
        let open = {
            let mut s = st.lock().unwrap();
            s.open = !s.open;
            s.dirty = true;
            s.applied_page = None;
            s.open
        };
        if ctx.ui_exists(PO_UI_PATH) {
            ctx.ui_set_visible(PO_UI_PATH, open);
        }
    }
    // 原生排名页（rank.ui）打开且选中「中国」标签页时，自动叠加当前所看分组徽标（一组/二组/三组 或 S/A/B 组）。
    po_tick_rank_badge(ctx, st);

    // 面板关闭时仅维护底部「综合赛制」按钮，跳过 85+ 次/帧的面板子树巡检。
    let is_open = st.lock().unwrap().open;
    if !is_open {
        po_ensure_btn(ctx, st);
        let need_hide = {
            let mut s = st.lock().unwrap();
            s.applied_page = None;
            if s.visible_set {
                s.visible_set = false;
                true
            } else {
                false
            }
        };
        if need_hide && ctx.ui_exists(PO_UI_PATH) {
            let _ = ctx.ui_set_visible(PO_UI_PATH, false);
        }
        return;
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
        let page = st.lock().unwrap().page;
        po_redraw(ctx, page, st);
        st.lock().unwrap().dirty = false;
    }
}

/// 返回这一帧开始时的 `rows`（调用方用它判断「刚建了新的一批」，需要补一次绘制）。
pub(crate) fn po_ensure_ui(ctx: &mut StableClient<'_>, st: &Arc<Mutex<PoState>>) -> usize {
    let rows0 = st.lock().unwrap().rows;
    po_ensure_btn(ctx, st);
    if !ctx.ui_exists(PO_UI_PATH) {
        // ⚠️ 旧代码是 `fail >= 3` 就整局放弃建面板 —— 一次瞬时失败（比如那一帧
        // 原生 UI 还没就绪）会让人再也打不开面板，且 `fail` 只在离开游戏界面
        // 才归零。改成计数到 3 次后**降频重试**而不是放弃。
        let fails = st.lock().unwrap().fail;
        let retry = fails < 3 || st.lock().unwrap().frames % 120 == 0;
        if retry {
            if po_spawn_tree(ctx, "main", PO_ROOT_SRC) {
                st.lock().unwrap().fail = 0;
            } else {
                st.lock().unwrap().fail = fails.saturating_add(1);
            }
        }
        // 根节点还没有 ⇒ 只能先回去；下一帧重试。
        if !ctx.ui_exists(PO_UI_PATH) {
            po_log_throttled(st, "root missing (retrying)");
            return rows0;
        }
    }
    let shell = format!("{PO_UI_PATH}.panel");
    let mut tree_changed = false;
    if !ctx.ui_exists(&shell) {
        // 同样不能 return：面板外壳被引擎重建掉的那一刻，下面「设置根可见性 +
        // 应用页签 + 写诊断」必须照常跑到，否则面板就又变成一块看不见的死 UI。
        let _ = po_spawn_tree(ctx, PO_UI_PATH, PO_SHELL_SRC);
        // 我们刚重建了这个子树 ⇒ 它名下的绑定全部作废，下一帧重绑。
        po_unbind_under(st, &shell);
        {
            let mut s = st.lock().unwrap();
            s.rebuilds = s.rebuilds.saturating_add(1);
            s.applied_page = None;
            s.page_sigs = Default::default();
            s.header_po_sig.clear();
        }
        tree_changed = true;
    }
    let header = format!("{shell}.header");
    if !ctx.ui_exists(&header) {
        // 建不出 header 也不能 return：下面还要设置根节点可见性并写日志，
        // 提前返回会让面板整个「隐形」（根节点可见性永远不再被更新）。
        let _ = po_spawn_tree(ctx, &shell, &po_header_src());
        po_unbind_under(st, &header);
        tree_changed = true;
    }
    // 面板打开且所有子树都已就绪时，每 30 帧（0.5s）做一次全量绑定/节点存活巡检即可，
    // 不在 60 FPS 每一帧重复扫描 24+ 个按钮与 12 行资格赛节点；子树刚建/刚重建/绑定未满时立即巡检。
    let (frames_now, all_built, need_audit) = {
        let s = st.lock().unwrap();
        let built = s.rows >= PO_ROWS
            && s.an_rows >= AN_MAX_ROWS
            && s.sab_rows >= SAB_TOTAL_ROWS
            && s.rot_p_rows >= ROT_PLAYER_SLOTS
            && s.rot_d_rows >= ROT_D8_SLOTS
            && s.hon_hist_rows >= HON_HIST_SLOTS;
        let audit = tree_changed || !built || s.bound.len() < 52 || s.frames % 30 == 0;
        (s.frames, built, audit)
    };
    let _ = frames_now;
    if need_audit {
        let mut to_bind: Vec<(String, u8)> = Vec::new();
        let close_path = format!("{shell}.header.close");
        if ctx.ui_exists(&close_path) {
            to_bind.push((close_path, u8::MAX)); // u8::MAX = 关面板
        }
        // 全屏遮罩：点空白处也关面板（兜底，见 `PO_ROOT_SRC` 的说明）。
        let fade_path = format!("{PO_UI_PATH}.fade");
        if ctx.ui_exists(&fade_path) {
            to_bind.push((fade_path, u8::MAX));
        }
        for (path, page) in [
            (SAB_TAG_PATH, 0u8),
            (AN_TAG_PATH, 1),
            (AN_TAG_PO_PATH, 2),
            (ROT_TAG_PATH, 3),
            (HON_TAG_PATH, 4),
        ] {
            if ctx.ui_exists(path) {
                to_bind.push((path.to_string(), page));
            }
        }
        // 荣誉殿堂页（page == 4）：双视图切换、观看颁奖典礼、历届荣誉墙 24 个行按钮。
        let hon_page = format!("{shell}.hon");
        if ctx.ui_exists(&hon_page) {
            for (suffix, mode) in [("mode_lk", 0u8), ("mode_ap", 1u8)] {
                let mp = format!("{hon_page}.{suffix}");
                if ctx.ui_exists(&mp) && !st.lock().unwrap().bound.contains(&mp) {
                    po_bind_hon_mode(ctx, st, &mp, mode);
                    st.lock().unwrap().bound.insert(mp);
                }
            }
            let gp = format!("{hon_page}.gala_play");
            if ctx.ui_exists(&gp) && !st.lock().unwrap().bound.contains(&gp) {
                po_bind_hon_gala_btn(ctx, st, &gp);
                st.lock().unwrap().bound.insert(gp);
            }
            let hcont = format!("{hon_page}.hlist.contents");
            for i in 0..HON_HIST_SLOTS {
                let hp = format!("{hcont}.hev{i}");
                if ctx.ui_exists(&hp) && !st.lock().unwrap().bound.contains(&hp) {
                    po_bind_hon_hist(ctx, st, &hp, i);
                    st.lock().unwrap().bound.insert(hp);
                }
            }
        }
        // 年总大名单页：左栏 12 个选手切换按钮 + 重置最优 7 人按钮 + 右上角 5Ban(3+2) 开关按钮。
        let rot_page = format!("{shell}.rot");
        if ctx.ui_exists(&rot_page) {
            let preset_path = format!("{rot_page}.preset");
            if ctx.ui_exists(&preset_path) && !st.lock().unwrap().bound.contains(&preset_path) {
                po_bind_rot_reset(ctx, st, &preset_path);
                st.lock().unwrap().bound.insert(preset_path);
            }
            let ban5_path = format!("{rot_page}.ban5_btn");
            if ctx.ui_exists(&ban5_path) && !st.lock().unwrap().bound.contains(&ban5_path) {
                po_bind_ban5_toggle(ctx, st, &ban5_path);
                st.lock().unwrap().bound.insert(ban5_path);
            }
            for i in 0..ROT_PLAYER_SLOTS {
                let pbtn = format!("{rot_page}.pbtn{i}");
                if ctx.ui_exists(&pbtn) && !st.lock().unwrap().bound.contains(&pbtn) {
                    po_bind_rot_slot(ctx, st, &pbtn, i);
                    st.lock().unwrap().bound.insert(pbtn);
                }
            }
        }
        // 突围赛 4 个挑人按钮：路径常驻，绑一次即可（队 id 在闭包里现读，
        // 见 `po_bind_pick`）。它们不走 `to_bind` 那条页签通道，单独处理。
        let brk = format!("{shell}.an.qual.brk");
        for i in 0..4 {
            let path = format!("{brk}.bopt{i}");
            if !ctx.ui_exists(&path) {
                continue;
            }
            if st.lock().unwrap().bound.contains(&path) {
                continue;
            }
            po_bind_pick(ctx, st, &path, i);
            st.lock().unwrap().bound.insert(path);
        }
        // 节点被引擎重建后旧 handler 随节点一起没了，剔掉这些条目才能重绑。
        {
            let mut s = st.lock().unwrap();
            let live = s.bound.iter().filter(|p| ctx.ui_exists(p)).cloned().collect::<Vec<_>>();
            s.bound = live.into_iter().collect();
        }
        for (path, page) in to_bind {
            if st.lock().unwrap().bound.contains(&path) {
                continue;
            }
            if page == u8::MAX {
                po_bind(ctx, st, &path, true);
            } else {
                po_bind_tab(ctx, st, &path, page);
            }
            st.lock().unwrap().bound.insert(path);
        }
        // 旧诊断字段（仅日志用）：`handlers` = 有没有绑上任何东西。
        {
            let mut s = st.lock().unwrap();
            s.handlers = !s.bound.is_empty();
            s.tabs_bound = s.bound.contains(AN_TAG_PATH);
        }
    }
    let mut spawned_any = tree_changed;
    if need_audit || !all_built {
    // 常规赛 SAB 页（三列 × 6 行，不用滚动）。
    //
    // ⚠️ 建不出来**不 return**：这页排在积分榜和对阵卡之前，一旦它连续失败
    // 就会把后面两页一起卡死（面板永远只有两页）。三页互相独立，各自下一帧
    // 还会再试。
    if !ctx.ui_exists(&format!("{shell}.sab")) {
        let _ = po_spawn_tree(ctx, &shell, &sab_page_src());
        spawned_any = true;
    }
    // SAB 的 18 行静态行（先建出来，内容每帧填）。和积分榜一样一次性建满。
    let mut sab_rows = st.lock().unwrap().sab_rows;
    if sab_rows >= SAB_TOTAL_ROWS && !ctx.ui_exists(&format!("{shell}.sab.srow0.rank")) {
        sab_rows = 0;
        st.lock().unwrap().sab_rows = 0;
    }
    if sab_rows < SAB_TOTAL_ROWS {
        let end = (sab_rows + 6).min(SAB_TOTAL_ROWS);
        for i in sab_rows..end {
            let _ = po_spawn_tree(ctx, &format!("{shell}.sab"), &sab_row_src(i));
        }
        {
            let mut s = st.lock().unwrap();
            s.sab_rows = end;
            // 刚建出新行：它们还没填过内容，补一次绘制。否则要等下一轮
            // 秒级重绘（`frames % 60`）才显示，看着像「这页是空的」。
            if s.open {
                s.dirty = true;
            }
        }
        spawned_any = true;
    }
    // 积分榜页面本体（含 scroll_view）。建不出也不影响对阵页。
    if !ctx.ui_exists(&format!("{shell}.an")) {
        // ⚠️ 这里**绝不能 return**：它一排在对阵卡前面，而且函数末尾还有
        // 「设置根可见性 + 应用页签 + 写日志」。旧代码在 `an` 建不出来时直接
        // `return rows0`，于是根节点可见性再也不更新、页签也不应用、诊断也不写
        // —— 用户看到的就是「面板点了没反应、关不掉、也切不了页」，而反馈存档
        // 里连一行诊断都没有。用户报的故障正是这个形状。
        let _ = po_spawn_tree(ctx, &shell, &an_page_src());
        spawned_any = true;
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
    // 积分榜行：**一次性建满 AN_MAX_ROWS 行**，多出来的隐藏。
    //
    // 为什么不像对阵卡那样增量建：`#contents` 是 `child_type: TopToBottom`，
    // 引擎按子节点顺序自动排布局。逐帧追加会让行边建边往下跳、滚动条高度也抖。
    // 每行很轻（6 个 label + 1 个图），一次建 64 行没有问题。
    let an_pages = format!("{shell}.an.list.contents");
    let mut an_rows = st.lock().unwrap().an_rows;
    if an_rows >= AN_MAX_ROWS && !ctx.ui_exists(&format!("{an_pages}.row0.rank")) {
        an_rows = 0; // 标记建完但节点其实不在：重建
        st.lock().unwrap().an_rows = 0;
    }
    if an_rows < AN_MAX_ROWS {
        let end = (an_rows + 8).min(AN_MAX_ROWS);
        for i in an_rows..end {
            let _ = po_spawn_tree(ctx, &an_pages, &an_row_src(i));
        }
        st.lock().unwrap().an_rows = end;
        spawned_any = true;
    }
    // 资格赛两块小榜（年总页右栏下半部）。节点很轻（12 行 × 3 个 label），
    // 一次建满，不进 `PoState` 计数。
    let qual = format!("{shell}.an.qual");
    if ctx.ui_exists(&qual) {
        for col in 0..2 {
            for i in 0..QUAL_ROWS {
                let probe = if col == 0 {
                    format!("{qual}.qm{i}.qmrank{i}")
                } else {
                    format!("{qual}.qe{i}.qerank{i}")
                };
                if !ctx.ui_exists(&probe) {
                    let _ = po_spawn_tree(ctx, &qual, &qual_row_src(col, i));
                    spawned_any = true;
                }
            }
        }
    }
    // 年总 7 人大名单与大师轮换页（page == 3）。
    if !ctx.ui_exists(&format!("{shell}.rot")) {
        let _ = po_spawn_tree(ctx, &shell, &rot_page_src());
        spawned_any = true;
    }
    let mut rot_p_rows = st.lock().unwrap().rot_p_rows;
    if rot_p_rows >= ROT_PLAYER_SLOTS && !ctx.ui_exists(&format!("{shell}.rot.pbtn0")) {
        rot_p_rows = 0;
        st.lock().unwrap().rot_p_rows = 0;
    }
    if rot_p_rows < ROT_PLAYER_SLOTS {
        let end = (rot_p_rows + 6).min(ROT_PLAYER_SLOTS);
        for i in rot_p_rows..end {
            let _ = po_spawn_tree(ctx, &format!("{shell}.rot"), &rot_player_btn_src(i));
        }
        let mut s = st.lock().unwrap();
        s.rot_p_rows = end;
        if s.open {
            s.dirty = true;
        }
        spawned_any = true;
    }
    let mut rot_d_rows = st.lock().unwrap().rot_d_rows;
    if rot_d_rows >= ROT_D8_SLOTS && !ctx.ui_exists(&format!("{shell}.rot.drow0.dname")) {
        rot_d_rows = 0;
        st.lock().unwrap().rot_d_rows = 0;
    }
    if rot_d_rows < ROT_D8_SLOTS {
        let end = (rot_d_rows + 4).min(ROT_D8_SLOTS);
        for i in rot_d_rows..end {
            let _ = po_spawn_tree(ctx, &format!("{shell}.rot"), &rot_d8_row_src(i));
        }
        let mut s = st.lock().unwrap();
        s.rot_d_rows = end;
        if s.open {
            s.dirty = true;
        }
        spawned_any = true;
    }
    // 荣誉殿堂页（page == 4）与历届荣誉墙 24 行。
    if !ctx.ui_exists(&format!("{shell}.hon")) {
        let _ = po_spawn_tree(ctx, &shell, &hon_page_src());
        st.lock().unwrap().hon_hist_rows = 0;
        spawned_any = true;
    }
    let hon_contents = format!("{shell}.hon.hlist.contents");
    if ctx.ui_exists(&hon_contents) {
        let mut hon_rows = st.lock().unwrap().hon_hist_rows;
        if hon_rows >= HON_HIST_SLOTS && !ctx.ui_exists(&format!("{hon_contents}.hev0.title")) {
            hon_rows = 0;
            st.lock().unwrap().hon_hist_rows = 0;
        }
        if hon_rows < HON_HIST_SLOTS {
            let end = (hon_rows + 8).min(HON_HIST_SLOTS);
            for i in hon_rows..end {
                let _ = po_spawn_tree(ctx, &hon_contents, &hon_hist_row_src(i));
            }
            let mut s = st.lock().unwrap();
            s.hon_hist_rows = end;
            if s.open {
                s.dirty = true;
            }
            spawned_any = true;
        }
    }
    if rows_before_end_changed(st, rows0) {
        spawned_any = true;
    }
    } // end `if need_audit || !all_built`

    let (open, claimed, page_now, applied_now) = {
        let s = st.lock().unwrap();
        (s.open, s.visible_set, s.page, s.applied_page)
    };
    let mut swapped_now = false;
    if open && claimed && po_root_was_swapped(ctx.ui_visible(PO_UI_PATH)) {
        // 明确证据：设过 true，读回 false ⇒ 这个节点不是我们设过的那个。
        po_log_file("root node swapped (visible reset) — rebinding panel");
        let mut s = st.lock().unwrap();
        s.bound.clear();
        s.swapped = s.swapped.saturating_add(1);
        s.visible_set = false;
        s.applied_page = None;
        s.page_sigs = Default::default();
        s.header_po_sig.clear();
        s.dirty = true;
        swapped_now = true;
    }
    if !claimed || swapped_now || !open {
        let set_ok = ctx.ui_set_visible(PO_UI_PATH, open);
        st.lock().unwrap().visible_set = open && set_ok;
    }
    // 仅在切页 / 刚打开 / 有新子树建出或根被替换时应用页签可见性（不再 60 FPS 无意义刷 43 次 UI FFI）。
    if open && (applied_now != Some(page_now) || spawned_any || swapped_now) {
        po_apply_page(ctx, st);
        let mut s = st.lock().unwrap();
        s.applied_page = Some(page_now);
        s.page_sigs[(page_now as usize).min(4)].clear();
        s.dirty = true;
    }
    // 面板自检：把「节点到底建出来没有」落盘到日志文件。
    //
    // ⚠️⚠️ 两条硬约束（都是被实测教出来的）：
    //
    //   ① **不在客户端里写 save_set_string**。1.6.20 第一版把指纹写进存档，指纹里
    //      带了帧号 ⇒ 每帧都「变了」⇒ 每帧把 50MB 存档标脏并写盘 ⇒ 一进管理界面
    //      就卡死（实测：存档停在读档后那一刻，游戏无响应）。面板诊断本来就不该
    //      碰存档；需要的话由服务端在 tick 里写，客户端只写自己的日志文件。
    //
    //   ② **日志按帧节流**。即使指纹写错了（比如未来又塞进一个每帧都变的量），
    //      最多也是每 2 秒一次 fsync，不会拖住 UI 线程。
    //
    // 指纹本身只含离散状态（节点在不在、绑了几个），不带任何每帧变化的数。
    // 只在**面板打开时**写日志。平时打游戏（面板关着）零文件 I/O、零存档写入 ——
    // 1.6.20 第一版就是因为在客户端每帧碰存档把游戏卡死的。
    if open && st.lock().unwrap().frames % 120 == 0 {
        let shell2 = format!("{PO_UI_PATH}.panel");
        let (rows_n, an_n, sab_n, binds, clicks, btn_ok, nbound, evts, rebs, swps) = {
            let s = st.lock().unwrap();
            (
                s.rows,
                s.an_rows,
                s.sab_rows,
                s.btn_binds,
                s.clicks,
                s.btn_bound,
                s.bound.len(),
                s.events,
                s.rebuilds,
                s.swapped,
            )
        };
        let key = format!(
            concat!(
                "open={} root={} fade={} shell={} header={} sab={} an={} close={} ",
                "sabtab={} antab={} potab={} bound={} r0name={} rows={} an_rows={} sab_rows={} ",
                "btn={} btnbinds={} clicks={} events={} rebuilds={} swapped={}",
            ),
            open as u8,
            ctx.ui_exists(PO_UI_PATH) as u8,
            ctx.ui_exists(&format!("{PO_UI_PATH}.fade")) as u8,
            ctx.ui_exists(&shell2) as u8,
            ctx.ui_exists(&format!("{shell2}.header")) as u8,
            ctx.ui_exists(&format!("{shell2}.sab")) as u8,
            ctx.ui_exists(&format!("{shell2}.an")) as u8,
            ctx.ui_exists(&format!("{shell2}.header.close")) as u8,
            ctx.ui_exists(SAB_TAG_PATH) as u8,
            ctx.ui_exists(AN_TAG_PATH) as u8,
            ctx.ui_exists(AN_TAG_PO_PATH) as u8,
            nbound,
            ctx.ui_exists(&format!("{shell2}.r0.team0.name")) as u8,
            rows_n,
            an_n,
            sab_n,
            btn_ok as u8,
            binds,
            clicks,
            evts,
            rebs,
            swps,
        );
        let changed = st.lock().unwrap().last_diag != key;
        if changed {
            st.lock().unwrap().last_diag = key.clone();
            let frames = st.lock().unwrap().frames;
            po_log_file(&format!("frames={frames} {key}"));
        }
    }
    // 保活：引擎可能在两帧之间把 UI 树整体重建掉 —— 那么上一帧「节点都在」的
    // 判断根本观察不到 false，`bound` 里的记录会全都过期，表现为「面板还在显示，
    // 但 × 和页签全死」。这里以「页签节点在不在」为标准探针（它们在 header 里，
    // 和面板同生共死）：一旦探针缺失但 `bound` 记录说绑过，就整块作废重建。
    {
        let tabs_missing = !ctx.ui_exists(SAB_TAG_PATH)
            && !ctx.ui_exists(AN_TAG_PATH)
            && !ctx.ui_exists(AN_TAG_PO_PATH)
            && !ctx.ui_exists(ROT_TAG_PATH)
            && !ctx.ui_exists(HON_TAG_PATH);
        let stale = st.lock().unwrap().bound.iter().any(|p| p.contains(".header."));
        if tabs_missing && stale && ctx.ui_exists(PO_UI_PATH) {
            // 先摘掉面板外壳（含 header / 五页 / 卡片），下一帧从零重建。
            po_log_file("ui rebuilt by engine — respawning panel");
            let mut s = st.lock().unwrap();
            s.bound.clear();
            s.rows = 0;
            s.an_rows = 0;
            s.sab_rows = 0;
            s.rot_p_rows = 0;
            s.rot_d_rows = 0;
            s.hon_hist_rows = 0;
            s.applied_page = None;
            s.page_sigs = Default::default();
            s.header_po_sig.clear();
            s.dirty = true;
            drop(s);
            let shell = format!("{PO_UI_PATH}.panel");
            let _ = ctx.ui_remove_node(&shell);
        }
    }
    rows0
}

/// 「根节点缺失」一类的日志，只在状态变化时写，且最多每 2 秒一条（避免刷盘）。
pub(crate) fn po_log_throttled(st: &Arc<Mutex<PoState>>, msg: &str) {
    let mut s = st.lock().unwrap();
    if s.last_diag == msg || s.frames % 120 != 0 {
        return;
    }
    s.last_diag = msg.to_string();
    drop(s);
    po_log_file(msg);
}

// -- 单节点 spawn（host 拒绝一次声明多个节点的 source） --

pub(crate) struct PoNode {
    pub(crate) name: String,
    pub(crate) src: String,
    pub(crate) kids: Vec<PoNode>,
}

pub(crate) fn po_spawn_tree(ctx: &mut StableClient<'_>, parent: &str, src: &str) -> bool {
    match po_parse_node(src) {
        Some(n) => po_spawn_node(ctx, parent, &n),
        None => false,
    }
}

pub(crate) fn po_spawn_node(ctx: &mut StableClient<'_>, parent: &str, node: &PoNode) -> bool {
    let path = format!("{parent}.{}", node.name);
    let mut ok = true;
    if !ctx.ui_exists(&path) && !ctx.ui_spawn_source(parent, &node.src) {
        ok = false;
    }
    // ⚠️ **不能短路**。旧代码 `kids.iter().all(...)`：一个子节点建失败，
    // 排在它后面的兄弟节点就再也不会被尝试 —— 而父节点已经存在，`po_ensure_ui`
    // 里的 `if !ui_exists(父)` 门控也不会再调用这里，于是那些兄弟节点**永久缺失**
    // （比如 `#close` 排在 `#state` 后面，前者一失败后者就永远没有）。
    // 逐个子节点都试一遍，失败只影响它自己。
    for k in &node.kids {
        ok &= po_spawn_node(ctx, &path, k);
    }
    ok
}

pub(crate) fn po_find_open(b: &[u8], mut i: usize) -> Option<usize> {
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

pub(crate) fn po_match_close(b: &[u8], open: usize) -> Option<usize> {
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

pub(crate) fn po_stmt_start(b: &[u8], mut i: usize) -> bool {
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

pub(crate) fn po_parse_node(src: &str) -> Option<PoNode> {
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

pub(crate) fn po_split_body(body: &str) -> (String, Vec<PoNode>) {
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
pub(crate) const PO_PRESS_FRAMES: u64 = 4;

/// 这次触发算不算「一次新的按键」。`prev` 是上次接受过的帧号（`u64::MAX` = 还没按过）。
pub(crate) fn po_press_is_new(prev: u64, f: u64) -> bool {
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
/// 页签：点一下把面板切到指定的页（0 = 积分榜，1 = 对阵）。
/// 幂等 —— 重复投递只是重复设成同一页，不会像翻转那样互相抵消。
/// 绑定突围赛的一个挑人按钮：点击 → 发 `kpl.breaker.pick` 命令。
///
/// ⚠️ **闭包里只捕获槽位号，队 id 在点击那一刻从 `PoState` 现读**。
/// 理由：按钮节点是常驻的（4 个），每次重绘只改文字；如果绑定时把 team id
/// 捕获进闭包，一旦谁挑了对手、可选名单变了，闭包里的 id 就是过期的
/// —— 玩家点「AE」发出的是上一轮的队 id，而且**看起来一切正常**。
/// 路径 `slot` 不变 ⇒ 绑定只需要一次，id 永远新鲜。
pub(crate) fn po_bind_pick(ctx: &mut StableClient<'_>, st: &Arc<Mutex<PoState>>, path: &str, slot: usize) {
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
            let team = {
                let mut s = st.lock().unwrap();
                if s.brk_pending > 0 {
                    return; // 上一发还没回执，别刷命令。
                }
                let Some(&t) = s.brk_btn_teams.get(slot) else {
                    return; // 这一格现在没有队（面板尚未填/已定稿）
                };
                s.brk_pending = 1;
                s.brk_msg = format!("已发送：选 #{}…", t);
                s.dirty = true;
                t
            };
            // 命令发不出去（通道不可用）也要清 pending，否则按钮永久哑掉。
            if !c.send_command("kpl.breaker.pick", team.to_string().as_bytes()) {
                let mut s = st.lock().unwrap();
                s.brk_pending = 0;
                s.brk_msg = "发送失败（命令通道不可用）".to_string();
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

/// 消费服务端回执：突围赛挑对手 `kpl.breaker.ack` 与年总大名单调整 `kpl.roster7.ack`。
///
/// 每帧调用一次（在 `po_tick` 开头）。`take_events` 会抽干队列，因此所有回执在此集中消费。
pub(crate) fn po_drain_breaker_ack(ctx: &mut StableClient<'_>, st: &Arc<Mutex<PoState>>) -> bool {
    let events = ctx.take_events();
    if events.is_empty() {
        return false;
    }
    let mut changed = false;
    for ev in events {
        if ev.event == "kpl.breaker.ack" {
            let text = String::from_utf8_lossy(&ev.payload).to_string();
            let mut s = st.lock().unwrap();
            s.brk_pending = 0;
            s.brk_msg = match text.split('\t').next().unwrap_or("") {
                "ok" => "已提交。".to_string(),
                "err" => format!("没能提交：{}", text.split('\t').nth(1).unwrap_or("")),
                _ => text,
            };
            changed = true;
        } else if ev.event == "kpl.roster7.ack" {
            let text = String::from_utf8_lossy(&ev.payload).to_string();
            let mut s = st.lock().unwrap();
            s.rot_pending = 0;
            s.rot_msg = match text.split('\t').next().unwrap_or("") {
                "ok" => format!(
                    "✓ 大名单已更新（当前已选 {} 人）。",
                    text.split('\t').nth(1).unwrap_or("7")
                ),
                "err" => format!("⚠ {}", text.split('\t').nth(1).unwrap_or("")),
                _ => text,
            };
            changed = true;
        }
    }
    if changed {
        st.lock().unwrap().dirty = true;
    }
    changed
}

pub(crate) fn po_bind_tab(ctx: &mut StableClient<'_>, st: &Arc<Mutex<PoState>>, path: &str, page: u8) {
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
                s.page = page;
                s.dirty = true;
                // 玩家自己选了页，之后打开面板不再自动切默认页。
                s.page_touched = true;
            }
            po_apply_page(c, &st);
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

/// 按 `page` 切换五页（0 = SAB / 1 = 积分榜 / 2 = 对阵 / 3 = 年总大名单 / 4 = 荣誉殿堂）的可见性。
pub(crate) fn po_apply_page(ctx: &mut StableClient<'_>, st: &Arc<Mutex<PoState>>) {
    let page = st.lock().unwrap().page;
    let shell = format!("{PO_UI_PATH}.panel");
    if ctx.ui_exists(&format!("{shell}.sab")) {
        let _ = ctx.ui_set_visible(&format!("{shell}.sab"), page == 0);
    }
    if ctx.ui_exists(&format!("{shell}.an")) {
        let _ = ctx.ui_set_visible(&format!("{shell}.an"), page == 1);
    }
    if ctx.ui_exists(&format!("{shell}.rot")) {
        let _ = ctx.ui_set_visible(&format!("{shell}.rot"), page == 3);
    }
    if ctx.ui_exists(&format!("{shell}.hon")) {
        let _ = ctx.ui_set_visible(&format!("{shell}.hon"), page == 4);
    }
    for slot in 0..PO_ROWS {
        let p = format!("{shell}.r{slot}");
        if ctx.ui_exists(&p) {
            // 对阵页的卡片只在 page==2 时显示（内容由 po_redraw 填）。
            let _ = ctx.ui_set_visible(&p, page == 2);
        }
    }
    for (path, p) in [
        (SAB_TAG_PATH, 0u8),
        (AN_TAG_PATH, 1),
        (AN_TAG_PO_PATH, 2),
        (ROT_TAG_PATH, 3),
        (HON_TAG_PATH, 4),
    ] {
        let src = if page == p {
            "btn: { color: #124f43ff; } text: { color: #f4fffcff; }"
        } else {
            "btn: { color: #d9f4efff; } text: { color: #0f5b4dff; }"
        };
        let _ = ctx.ui_set_properties(path, src);
    }
    let round = po_read_sab_round(ctx);
    let _ = ctx.ui_set_text(SAB_TAG_PATH, sab_tab_label(round));
    let sub_txt = if page == 0 {
        sab_sub_text(round)
    } else {
        po_sub_text(page)
    };
    let _ = ctx.ui_set_text(&format!("{shell}.header.sub"), sub_txt);
}

/// 常规赛 SAB 页签按钮文字：第一轮显示「常规赛分组」，第二/三轮显示「常规赛 SAB」。
pub(crate) fn sab_tab_label(round: u8) -> &'static str {
    if round == 1 {
        "常规赛分组"
    } else {
        "常规赛 SAB"
    }
}

/// 常规赛三列列头文字：第一轮显示「一组 / 二组 / 三组」，第二/三轮显示「S 组 / A 组 / B 组」。
pub(crate) fn sab_col_headers(round: u8) -> [&'static str; 3] {
    if round == 1 {
        ["一组", "二组", "三组"]
    } else {
        ["S 组", "A 组", "B 组"]
    }
}

/// 常规赛面板副标题：按三轮真实赛制动态说明升降级 / 卡位赛 / 季后赛出线线。
pub(crate) fn sab_sub_text(round: u8) -> &'static str {
    match round {
        1 => "第一轮抽签分组（18 队三组单循环）：绿 = 1-2 名进 S 组，蓝 = 3-4 名进 A 组，灰 = 5-6 名落入 B 组。",
        2 => "第二轮 SAB 单循环（按首轮名次重分）：绿 = S1-4 稳留 S 组，橙 = S5-6 / A1-2（S/A 卡位赛 BO7），蓝 = A5-6 / B1-2（A/B 卡位赛 BO7）。",
        _ => "第三轮 SAB 单循环（季后赛定档）：绿 = S1-4 胜者组，蓝 = S5-6 与 A1-4 败者组，灰 = A5-6 与 B 组无缘季后赛。",
    }
}

/// 常规赛排名配色：随第一/二/三轮真实出线/卡位线动态变化。
pub(crate) fn sab_rank_color(round: u8, group: &str, rank: i64) -> &'static str {
    match round {
        1 => match rank {
            1 | 2 => "#37d5b3ff",
            3 | 4 => "#60a5faff",
            _ => "#6b7280ff",
        },
        2 => match (group, rank) {
            ("S", 1..=4) => "#37d5b3ff",
            ("S", 5 | 6) | ("A", 1 | 2) => "#f59e0bff",
            ("A", 5 | 6) | ("B", 1 | 2) => "#60a5faff",
            _ => "#6b7280ff",
        },
        _ => match (group, rank) {
            ("S", 1..=4) => "#37d5b3ff",
            ("S", 5 | 6) | ("A", 1..=4) => "#60a5faff",
            _ => "#6b7280ff",
        },
    }
}

/// 面板副标题：五页各一句，讲清当前这页在看什么。
pub(crate) fn po_sub_text(page: u8) -> &'static str {
    match page {
        0 => sab_sub_text(3),
        1 => "年总积分 = 春季赛 + 挑战者杯 + 夏季赛；前 8 直进年总（每组 2 支、榜一榜二避战），9-20 进资格赛。",
        3 => "年总大名单与大师轮换：16 强锁 7 人名单（首场开赛前可调）；直进 8 强在年总小组赛每场 BO5 全员均须登场。",
        4 => "荣誉殿堂：常规赛全 18 队加权最佳阵容与五大分路王、季后赛全 15 场荣誉、历届荣誉墙与颁奖盛典重播。",
        _ => "季后赛：15 场 BO7 · S/A 合流 · 四个比赛周（R1 → R2 → R3/R4 → 决赛周）",
    }
}

pub(crate) fn po_bind(ctx: &mut StableClient<'_>, st: &Arc<Mutex<PoState>>, path: &str, close: bool) {
    let last = Arc::new(AtomicU64::new(u64::MAX));
    let run = {
        let st = st.clone();
        let last = last.clone();
        move |c: &mut StableClient<'_>| {
            let f = {
                let mut s = st.lock().unwrap();
                // 诊断：事件**确实递到了 handler**（在去重之前计数）。
                // 和 `clicks`（去重之后）对比就能分开两种病因：
                //   · `events` 不涨  = 事件根本没到 handler（绑定/命中测试层）
                //   · `events` 涨而 `clicks` 不涨 = 到了但被去重吞掉
                s.events = s.events.saturating_add(1);
                s.frames
            };
            // 同一次按键：与上次接受过的按键相隔不足 PO_PRESS_FRAMES 帧。
            if !po_press_is_new(last.load(Ordering::SeqCst), f) {
                return;
            }
            last.store(f, Ordering::SeqCst);
            let mut s = st.lock().unwrap();
            s.clicks = s.clicks.saturating_add(1);
            // ⚠️ **不能翻转**。host 对同一按钮会同时投递 click 和 path-event 两个
            // 通道；只要两次投递间隔超过 PO_PRESS_FRAMES（人按住超过 ~67ms 很常见），
            // 去重就挡不住，翻转两次 = 开了又关 = 「点了没反应」。用户报的
            // 「老是有时候点不开」就是这个。
            // 改成幂等：点按钮永远「打开」，关闭只由面板上的 × 负责。
            // 这样重复投递再多也只是重复置 true，不会互相抵消。
            if close {
                s.open = false;
            } else {
                s.open = true;
                s.dirty = true;
                // 玩家没手动选过页时，按赛季阶段给默认页：
                //   季后赛对阵已生成（`kpl_po_board` 存在且非空）→ 对阵页
                //   否则 → 常规赛 SAB 页
                // 「常驻显示年总积分榜」是另一条：积分榜页永远可点，只是不做默认。
                if !s.page_touched {
                    let has_po = c
                        .save_get_string(PO_BOARD_KEY)
                        .map(|b| b.lines().skip(1).any(|l| !l.trim().is_empty()))
                        .unwrap_or(false);
                    s.page = if has_po { 2 } else { 0 };
                }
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
    // 只写日志文件，不碰存档（见 `po_ensure_ui` 里关于客户端禁写存档的说明）。
    if !ok1 && !ok2 {
        po_log_file(&format!("register FAILED both channels: {path}"));
    }
}

/// 客户端面板的诊断日志文件。
///
/// 路径和 kpl_scout 的 `probe_dir()` 同一套（`%LOCALAPPDATA%\TeamSamoyed\
/// TeamfightManager2\<mod>\log.txt`）—— 那个文件在真机上一直好使，是实测过的。
/// 存档里的 `kpl_diag_po` 键在 50MB 存档里搜不到（引擎会压缩/编码），所以排障
/// 必须以这个文件为准。
#[cfg(not(test))]
pub(crate) fn po_log_path() -> std::path::PathBuf {
    let base = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".to_string());
    let dir = std::path::PathBuf::from(base)
        .join("TeamSamoyed")
        .join("TeamfightManager2")
        .join("kpl_sab");
    let _ = std::fs::create_dir_all(&dir);
    dir.join("log.txt")
}

/// 写一行诊断。失败一律忽略 —— 日志绝不能反过来影响游戏。
pub(crate) fn po_log_file(msg: &str) {
    #[cfg(test)]
    {
        let _ = msg;
        return;
    }
    #[cfg(not(test))]
    {
        use std::io::Write;
        // 超过 1MB 就轮换一次，免得一局玩下来把盘写满。
        let path = po_log_path();
        if let Ok(meta) = std::fs::metadata(&path) {
            if meta.len() > 1_000_000 {
                let _ = std::fs::remove_file(&path);
            }
        }
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
            let _ = writeln!(f, "[kpl_sab] {msg}");
        }
    }
}

/// 底部按钮每次被引擎重建后都要重新绑。`po_ensure_ui` 里调用。
pub(crate) fn po_ensure_btn(ctx: &mut StableClient<'_>, st: &Arc<Mutex<PoState>>) {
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

pub(crate) fn po_name(ctx: &StableClient<'_>, v: &str) -> String {
    // 空串 = 未定（不是 "0"）。T1 的 team id 就是 0，不能拿 0 当哨兵。
    v.parse::<usize>()
        .ok()
        .and_then(|id| ctx.team_name(id))
        .unwrap_or_else(|| "待定".to_string())
}

pub(crate) fn po_logo(ctx: &StableClient<'_>, v: &str) -> Option<String> {
    v.parse::<usize>()
        .ok()
        .and_then(|id| ctx.record_get_string(RecordKindV1::Team, id, "logo"))
}

/// 比分：-1 = 未打，写 "-"（和原版对阵卡一样）。
pub(crate) fn po_score(v: &str) -> String {
    match v.parse::<i64>() {
        Ok(n) if n >= 0 => n.to_string(),
        _ => "-".to_string(),
    }
}

/// 一行 = 一场：`(轮次, 日期, 队1名, 队2名, 比分1, 比分2, 队徽1, 队徽2)`。
pub(crate) struct PoCard {
    pub(crate) tag: String,
    pub(crate) date: String,
    pub(crate) t: [String; 2],
    pub(crate) s: [String; 2],
    pub(crate) logo: [Option<String>; 2],
}

pub(crate) fn po_read_card(ctx: &StableClient<'_>, line: &str) -> Option<PoCard> {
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

/// 积分榜的一行（从 `kpl_annual_board` 读出来）。
pub(crate) struct AnRow {
    pub(crate) rank: String,
    pub(crate) team: usize,
    pub(crate) total: i32,
    pub(crate) spring: i32,
    pub(crate) cup: i32,
    pub(crate) summer: i32,
    pub(crate) region: String,
}

/// 解析服务端发布的积分榜。首行 `v1` 是格式版本，跳过。
pub(crate) fn po_read_annual(ctx: &StableClient<'_>) -> Vec<AnRow> {
    let Some(board) = ctx.save_get_string(ANNUAL_BOARD_KEY) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (n, line) in board.lines().enumerate() {
        if n == 0 {
            continue; // v1
        }
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() < 7 {
            continue;
        }
        let Ok(team) = f[1].parse::<usize>() else { continue };
        out.push(AnRow {
            rank: f[0].to_string(),
            team,
            total: f[2].parse().unwrap_or(0),
            spring: f[3].parse().unwrap_or(0),
            cup: f[4].parse().unwrap_or(0),
            summer: f[5].parse().unwrap_or(0),
            region: f[6].to_string(),
        });
    }
    out
}

/// 资格赛两组战绩的一行（客户端从 `kpl_qual_board` 读）。
#[allow(dead_code)]
pub(crate) struct QualRow {
    pub(crate) rank: String,
    pub(crate) team: usize,
    /// 大场积分（每赢一个大场 +1）。
    pub(crate) wins: i64,
    pub(crate) losses: i64,
    pub(crate) set_win: i64,
    pub(crate) set_lose: i64,
    /// 小分 = 净胜小局（3-1 → +2，1-3 → -2）。
    pub(crate) set_diff: i64,
}

/// 读资格赛榜。返回 `(状态, 大师组, 精英组)`，状态见 `publish_qual_board`。
pub(crate) fn po_read_qual(ctx: &StableClient<'_>) -> (&'static str, Vec<QualRow>, Vec<QualRow>) {
    let mut m = Vec::new();
    let mut e = Vec::new();
    let Some(board) = ctx.save_get_string(QUAL_BOARD_KEY) else {
        return ("none", m, e);
    };
    let mut state = "none";
    for (n, line) in board.lines().enumerate() {
        if n == 0 {
            if let Some(s) = line.split('\t').nth(1) {
                state = match s {
                    "run" => "run",
                    "done" => "done",
                    _ => "none",
                };
            }
            continue;
        }
        let f: Vec<&str> = line.split('\t').collect();
        // v2 = 8 列（末尾多一个小分 set_diff）。旧的 7 列数据可能还在存档里
        // （升级前发布的），小分退化成 set_win - set_lose。
        if f.len() < 7 {
            continue;
        }
        let Ok(team) = f[2].parse::<usize>() else { continue };
        let set_win: i64 = f[5].parse().unwrap_or(0);
        let set_lose: i64 = f[6].parse().unwrap_or(0);
        let row = QualRow {
            rank: f[1].to_string(),
            team,
            wins: f[3].parse().unwrap_or(0),
            losses: f[4].parse().unwrap_or(0),
            set_win,
            set_lose,
            set_diff: f
                .get(7)
                .and_then(|x| x.parse().ok())
                .unwrap_or(set_win - set_lose),
        };
        if f[0] == "M" {
            m.push(row);
        } else {
            e.push(row);
        }
    }
    (state, m, e)
}

/// 画资格赛两块小榜。
pub(crate) fn po_redraw_qual(ctx: &mut StableClient<'_>, st: &Arc<Mutex<PoState>>) {
    let shell = format!("{PO_UI_PATH}.panel");
    let qual = format!("{shell}.an.qual");
    if !ctx.ui_exists(&qual) {
        return;
    }
    let (state, masters, elite) = po_read_qual(ctx);
    let title = match state {
        "run" => "年总资格赛（擂台赛 · 进行中）",
        "done" => "年总资格赛（已定稿）",
        _ => "年总资格赛（尚未开始 · 各赛区夏季总决赛打完后排定）",
    };
    let _ = ctx.ui_set_text(&format!("{qual}.qhead"), title);
    for (col, rows) in [(0usize, &masters), (1usize, &elite)] {
        let tag = if col == 0 { "m" } else { "e" };
        for i in 0..QUAL_ROWS {
            let base = format!("{qual}.q{tag}{i}");
            if !ctx.ui_exists(&format!("{base}.q{tag}rank{i}")) {
                continue;
            }
            match rows.get(i) {
                Some(r) => {
                    let _ = ctx.ui_set_visible(&base, true);
                    let _ = ctx.ui_set_text(&format!("{base}.q{tag}rank{i}"), &r.rank);
                    let _ = ctx.ui_set_text(
                        &format!("{base}.q{tag}name{i}"),
                        &ctx.team_name(r.team).unwrap_or_else(|| format!("#{}", r.team)),
                    );
                    let _ = ctx.ui_set_text(
                        &format!("{base}.q{tag}pts{i}"),
                        &format!("{}", r.wins),
                    );
                    let diff = r.set_diff;
                    let _ = ctx.ui_set_text(
                        &format!("{base}.q{tag}diff{i}"),
                        &if diff > 0 {
                            format!("+{diff}")
                        } else {
                            format!("{diff}")
                        },
                    );
                }
                None => {
                    let _ = ctx.ui_set_visible(&base, false);
                }
            }
        }
    }
    po_redraw_breaker(ctx, &qual, st);
}

/// 画突围赛区块（嵌在资格赛小榜下方）。
///
/// 数据来自服务端落盘的 `kpl_breaker_board`（见 `publish_breaker_board`）：
///   `v1\t<state>` / `S\tseed5\tseed6` / `C\t可挑队列表` / `P\t...` ×3 / `K\t...`
pub(crate) fn po_redraw_breaker(ctx: &mut StableClient<'_>, qual: &str, st: &Arc<Mutex<PoState>>) {
    let brk = format!("{qual}.brk");
    if !ctx.ui_exists(&format!("{brk}.bhead")) {
        return;
    }
    let board = ctx.save_get_string(BREAKER_BOARD_KEY).unwrap_or_default();
    let mut state = "none";
    let mut seeds: Option<(usize, usize)> = None;
    let mut pickable: Vec<usize> = Vec::new();
    let mut picks: Vec<String> = Vec::new(); // K 行：玩家亲手挑的
    let mut actual: Vec<String> = Vec::new(); // A 行：实际生效的对手（含代选）
    // 每行：(场次, 队A id, 队B id, 日期, 结果串)
    let mut rows: Vec<(String, String, String, String, String)> = Vec::new();
    for line in board.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        match f.first().copied().unwrap_or("") {
            "v1" => state = f.get(1).copied().unwrap_or("none"),
            "S" if f.len() >= 3 => {
                if let (Ok(a), Ok(b)) = (f[1].parse(), f[2].parse()) {
                    seeds = Some((a, b));
                }
            }
            "C" if f.len() >= 2 => {
                pickable = f[1]
                    .split(',')
                    .filter_map(|x| x.trim().parse().ok())
                    .collect();
            }
            "K" => picks = f.iter().skip(1).map(|s| s.to_string()).collect(),
            "A" => actual = f.iter().skip(1).map(|s| s.to_string()).collect(),
            "P" if f.len() >= 6 => rows.push((
                f[1].to_string(),
                f[2].to_string(),
                f[3].to_string(),
                f[4].to_string(),
                f[5].to_string(),
            )),
            _ => {}
        }
    }
    let head = match state {
        "ready" => "年总突围赛（单败 BO7 · 进行中）",
        "done" => "年总突围赛（已结束）",
        _ => "年总突围赛（单败 BO7 · 尚未开始）",
    };
    let _ = ctx.ui_set_text(&format!("{brk}.bhead"), head);

    // 提示行：谁有挑选权、当前挑到哪一步。
    let hint = if state == "none" {
        "资格赛定稿后自动生成 3 场 BO7；大师 5 / 大师 6 挑对手。".to_string()
    } else {
        let who = seeds
            .map(|(a, b)| {
                format!(
                    "有挑选权：{} / {}",
                    ctx.team_name(a).unwrap_or_else(|| format!("#{a}")),
                    ctx.team_name(b).unwrap_or_else(|| format!("#{b}"))
                )
            })
            .unwrap_or_default();
        let picked = picks
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.is_empty())
            .map(|(i, s)| {
                let n = s
                    .parse::<usize>()
                    .ok()
                    .and_then(|t| ctx.team_name(t))
                    .unwrap_or_else(|| s.clone());
                format!("第{}次已挑 {}", i + 1, n)
            })
            .collect::<Vec<_>>()
            .join(" / ");
        if picked.is_empty() {
            format!("{who}（都还没挑）")
        } else {
            format!("{who} · {picked}")
        }
    };
    let _ = ctx.ui_set_text(&format!("{brk}.bhint"), &hint);

    for i in 0..BREAKER_MATCHES {
        let Some((_, a, b, date, res)) = rows.get(i) else {
            // 没有这一场 ⇒ 整个行隐藏（不能留空行）。
            if ctx.ui_exists(&format!("{brk}.brow{i}")) {
                let _ = ctx.ui_set_visible(&format!("{brk}.brow{i}"), false);
            }
            continue;
        };
        let base = format!("{brk}.brow{i}");
        if !ctx.ui_exists(&format!("{base}.bteam{i}a")) {
            continue;
        }
        let _ = ctx.ui_set_visible(&base, true);
        // 先把两个队名解析出来再写 UI：闭包持着 `&ctx` 的话，循环里的
        // `ui_set_text(&mut ctx)` 会同时要可变借用（编译期直接报错）。
        let name_a = a
            .parse::<usize>()
            .ok()
            .and_then(|t| ctx.team_name(t))
            .unwrap_or_else(|| format!("#{a}"));
        let name_b = b
            .parse::<usize>()
            .ok()
            .and_then(|t| ctx.team_name(t))
            .unwrap_or_else(|| format!("#{b}"));
        let day = date.split('T').next().unwrap_or("");
        let _ = ctx.ui_set_text(&format!("{base}.bdate{i}"), day);
        let _ = ctx.ui_set_text(&format!("{base}.bteam{i}a"), &name_a);
        let _ = ctx.ui_set_text(&format!("{base}.bteam{i}b"), &name_b);
        // 结果串 = "winner:scoreA:scoreB"。
        let score = res
            .split(':')
            .collect::<Vec<_>>()
            .as_slice()
            .try_into()
            .ok()
            .and_then(|[_, s1, s2]: [&str; 3]| {
                Some(format!("{s1}:{s2}"))
            })
            .unwrap_or_else(|| "vs".to_string());
        let _ = ctx.ui_set_text(&format!("{base}.bscore{i}"), &score);
    }

    // 底部：可挑名单 / 已定稿的胜者。
    let tail = if state == "done" {
        let winners: Vec<String> = rows
            .iter()
            .filter_map(|(_, a, b, _, res)| {
                let w = res.split(':').next()?.parse::<usize>().ok()?;
                let a_id = a.parse::<usize>().ok()?;
                let pick = if w == a_id { a } else { b };
                ctx.team_name(w).or_else(|| Some(format!("#{pick}")))
            })
            .collect();
        format!("晋级：{}", winners.join(" / "))
    } else if pickable.is_empty() {
        String::new()
    } else {
        format!(
            "可挑：{}",
            pickable
                .iter()
                .map(|&t| ctx.team_name(t).unwrap_or_else(|| format!("#{t}")))
                .collect::<Vec<_>>()
                .join(" / ")
        )
    };
    let _ = ctx.ui_set_text(&format!("{brk}.bpick"), &tail);

    // 挑人按钮：只有当前玩家是有挑选权的大师、且还没挑过时才显示。
    let mine = ctx.player_team_id();
    let name_of = |t: usize| ctx.team_name(t).unwrap_or_else(|| format!("#{t}"));
    let btns = breaker_buttons(state, seeds, &pickable, &picks, &actual, mine, name_of);
    let _ = ctx.ui_set_text(&format!("{brk}.bchoose"), &btns.hint);
    // 先把「每一格对应哪支队」记进状态，再画：按钮的 click 闭包点击时从
    // `brk_btn_teams` 现读（见 `po_bind_pick`），所以必须与屏幕上的文字同步。
    {
        let te: Vec<usize> = btns.slots.iter().map(|(t, _)| *t).collect();
        let mut s = st.lock().unwrap();
        if s.brk_btn_teams != te {
            s.brk_btn_teams = te;
        }
    }
    for i in 0..4 {
        let path = format!("{brk}.bopt{i}");
        if !ctx.ui_exists(&path) {
            continue;
        }
        match btns.slots.get(i) {
            Some((_, label)) => {
                let _ = ctx.ui_set_visible(&path, true);
                let _ = ctx.ui_set_text(&path, label);
            }
            None => {
                let _ = ctx.ui_set_visible(&path, false);
            }
        }
    }

    // 底部一行：优先显示服务端回执（成功/拒绝理由），否则是阶段说明。
    let msg = st.lock().unwrap().brk_msg.clone();
    let done_text = if !msg.is_empty() {
        msg
    } else if state == "done" {
        "3 个胜者已进年总。".to_string()
    } else if state == "ready" {
        "没挑的按名次自动代选。".to_string()
    } else {
        String::new()
    };
    let _ = ctx.ui_set_text(&format!("{brk}.bdone"), &done_text);
}

pub(crate) fn po_rank_color(rank: usize) -> &'static str {
    match rank {
        1 => "#ffd76aff",
        2 => "#d8dde8ff",
        3 => "#d9a066ff",
        _ => "#8a93a6ff",
    }
}

/// 填积分榜每一行。
pub(crate) fn po_redraw_annual(ctx: &mut StableClient<'_>) {
    let shell = format!("{PO_UI_PATH}.panel");
    let contents = format!("{shell}.an.list.contents");
    let rows = po_read_annual(ctx);
    let n = rows.len().min(AN_MAX_ROWS);
    // 行是一次性建满 AN_MAX_ROWS 的（见 `po_ensure_ui`），多出来的必须隐藏，
    // 否则榜单底部会挂一排空行，滚动条也会比内容长。
    for i in n..AN_MAX_ROWS {
        let p = format!("{contents}.row{i}");
        if ctx.ui_exists(&p) {
            let _ = ctx.ui_set_visible(&p, false);
        }
    }
    for (i, r) in rows.iter().take(n).enumerate() {
        let base = format!("{contents}.row{i}");
        if !ctx.ui_exists(&format!("{base}.rank")) {
            continue; // 还没建出来，下一帧再说
        }
        let _ = ctx.ui_set_visible(&base, true);
        let _ = ctx.ui_set_text(&format!("{base}.rank"), &r.rank);
        let _ = ctx.ui_set_text(&format!("{base}.name"), &ctx.team_name(r.team).unwrap_or_else(|| format!("#{}", r.team)));
        let _ = ctx.ui_set_text(&format!("{base}.region"), &r.region);
        let _ = ctx.ui_set_text(
            &format!("{base}.detail"),
            &format!("{} / {} / {}", r.spring, r.cup, r.summer),
        );
        let _ = ctx.ui_set_text(&format!("{base}.total"), &r.total.to_string());
        // 前三名给奖牌色。
        let _ = ctx.ui_set_properties(
            &format!("{base}.rank"),
            &format!(
                "label {{ @\"asset/base/style/main#label\"; color: {}; }}",
                po_rank_color(i + 1)
            ),
        );
        match ctx.record_get_string(RecordKindV1::Team, r.team, "logo") {
            Some(l) => {
                let lp = format!("{base}.logo_slot.logo");
                let _ = ctx.ui_set_team_logo(&lp, &l);
                let _ = ctx.ui_set_visible(&lp, true);
            }
            None => {
                let _ = ctx.ui_set_visible(&format!("{base}.logo_slot.logo"), false);
            }
        }
    }
    // 空榜提示
    if n == 0 {
        let _ = ctx.ui_set_text(
            &format!("{shell}.an.empty_hint"),
            "年总积分榜尚未生成（各赛区季后赛打完后出现）",
        );
    }
    let _ = ctx.ui_set_visible(&format!("{shell}.an.empty_hint"), n == 0);
    // 右栏说明：讲清这套分是怎么算的，免得看到 0 分以为出错。
    let legend = "年总积分 = 春季赛 + 挑战者杯（大师赛）+ 夏季赛\n\
        · 春：冠 100 / 亚 80 / 3-4 名 60 / 5-6 名 40 / 7-8 名 20 / 9-10 名 10 / 11-12 名 5\n\
        · 夏：冠 120 / 亚 100 / 3-4 名 80 / 5-6 名 50 / 7-8 名 30 / 9-10 名 20 / 11-12 名 10\n\
        · 挑：只前 6 名得分 85 / 60 / 40 / 20 / 10 / 10\n\n\
        夏季赛未打完前夏季分记 0（不拿常规赛积分榜冒充最终名次）。\n\
        榜单只统计各赛区一级联赛；Academy / K甲 不计入。";
    let _ = ctx.ui_set_text(&format!("{shell}.an.legend"), legend);
}

/// SAB 页的一行（从 `kpl_sab_board` 读出来）。
pub(crate) struct SabRow {
    pub(crate) group: String,
    pub(crate) rank: String,
    pub(crate) team: usize,
    pub(crate) win: i64,
    pub(crate) lose: i64,
    pub(crate) set_win: i64,
    pub(crate) set_lose: i64,
}

/// 纯函数：解析服务端 `kpl_sab_board`（支持 `v2\t<round>` 与向下兼容旧 `v1`），返回 `(round, rows)`。
pub(crate) fn parse_sab_board(board: &str) -> (u8, Vec<SabRow>) {
    let mut round: u8 = 3;
    let mut out = Vec::new();
    for (n, line) in board.lines().enumerate() {
        if n == 0 {
            let mut parts = line.split('\t');
            if parts.next() == Some("v2") {
                if let Some(r) = parts.next().and_then(|s| s.trim().parse::<u8>().ok()) {
                    round = r.clamp(1, 3);
                }
            }
            continue;
        }
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() < 7 {
            continue;
        }
        let Ok(team) = f[2].parse::<usize>() else { continue };
        out.push(SabRow {
            group: f[0].to_string(),
            rank: f[1].to_string(),
            team,
            win: f[3].parse().unwrap_or(0),
            lose: f[4].parse().unwrap_or(0),
            set_win: f[5].parse().unwrap_or(0),
            set_lose: f[6].parse().unwrap_or(0),
        });
    }
    (round, out)
}

/// 读取当前常规赛轮次（1 / 2 / 3）；无数据或旧版 `v1` 默认按 3 处理。
pub(crate) fn po_read_sab_round(ctx: &StableClient<'_>) -> u8 {
    ctx.save_get_string(SAB_BOARD_KEY)
        .map(|b| parse_sab_board(&b).0)
        .unwrap_or(3)
}

/// 解析服务端发布的 SAB 积分（含轮次号）。
pub(crate) fn po_read_sab(ctx: &StableClient<'_>) -> (u8, Vec<SabRow>) {
    let Some(board) = ctx.save_get_string(SAB_BOARD_KEY) else {
        return (3, Vec::new());
    };
    parse_sab_board(&board)
}

/// 原生 `rank.ui` 中国页分组徽标源（位于 `#league.#header.#team` 右半空白区，不遮挡任何列头与下拉框）。
pub(crate) const RANK_BADGE_SRC: &str = r#"
kpl_grp_badge:color {
  x: 248px;
  y: 66px;
  width: 210px;
  height: 28px;
  color: #124f43ee;
  rounding: Uniform { rounding: 8; }
  ignore_event: true;
  visible: false;

  #text:label {
    @"asset/base/style/main#bold_label";
    x: 0px;
    y: 0px;
    width: 210px;
    height: 28px;
    size: 14;
    color: #7fffe2ff;
    align_x: Center;
    align_y: Center;
    text: "";
    ignore_event: true;
  }
}
"#;

/// 纯函数：根据轮次与分组代号生成 `rank.ui` 中国页分组徽标文字。
pub(crate) fn rank_group_badge_label(round: u8, group: &str) -> &'static str {
    match (round, group) {
        (1, "S") => "KPL 第一轮 · 一组",
        (1, "A") => "KPL 第一轮 · 二组",
        (1, "B") => "KPL 第一轮 · 三组",
        (_, "S") => "KPL · S 组",
        (_, "A") => "KPL · A 组",
        (_, "B") => "KPL · B 组",
        _ => "",
    }
}

/// 在原生排名页（`main.top.right.rank`）选中「中国」（`tab5`）且处于常规赛积分榜视图时，
/// 通过当前表格内可见的真队自动识别并显示分组徽标（一组/二组/三组 或 S/A/B 组），
/// 解决全 `div0` 联赛在原生下拉框标题雷同的分辨问题。
pub(crate) fn po_tick_rank_badge(ctx: &mut StableClient<'_>, st: &Arc<Mutex<PoState>>) {
    const RANK_ROOT: &str = "main.top.right.rank";
    const BADGE_PATH: &str = "main.top.right.rank.kpl_grp_badge";
    if !ctx.ui_exists(RANK_ROOT) {
        let mut s = st.lock().unwrap();
        if !s.rank_badge_text.is_empty() {
            s.rank_badge_text.clear();
        }
        return;
    }
    let frames = st.lock().unwrap().frames;
    if frames % 6 != 0 {
        return;
    }
    let cn_selected = ctx.ui_selectable_selected("main.top.right.rank.tabs.tab5") == Some(true);
    let league_vis = ctx.ui_visible("main.top.right.rank.league") == Some(true);
    if !cn_selected || !league_vis {
        if ctx.ui_exists(BADGE_PATH) && ctx.ui_visible(BADGE_PATH) == Some(true) {
            let _ = ctx.ui_set_visible(BADGE_PATH, false);
        }
        let mut s = st.lock().unwrap();
        if !s.rank_badge_text.is_empty() {
            s.rank_badge_text.clear();
        }
        return;
    }
    let (round, sab_rows) = po_read_sab(ctx);
    let mut name_to_group: HashMap<String, &str> = HashMap::with_capacity(sab_rows.len());
    for r in &sab_rows {
        if let Some(nm) = ctx.team_name(r.team) {
            let g = match r.group.as_str() {
                "S" => "S",
                "A" => "A",
                "B" => "B",
                _ => continue,
            };
            name_to_group.insert(nm, g);
        }
    }
    let mut detected: Option<&str> = None;
    let kids = ctx.ui_child_names("main.top.right.rank.league");
    for kid in kids {
        if kid == "header" {
            continue;
        }
        let tpath = format!("main.top.right.rank.league.{kid}.data.team.text");
        if let Some(txt) = ctx.ui_text(&tpath) {
            if let Some(&g) = name_to_group.get(txt.trim()) {
                detected = Some(g);
                break;
            }
        }
    }
    let label = detected.map(|g| rank_group_badge_label(round, g)).unwrap_or("");
    if label.is_empty() {
        if ctx.ui_exists(BADGE_PATH) && ctx.ui_visible(BADGE_PATH) == Some(true) {
            let _ = ctx.ui_set_visible(BADGE_PATH, false);
        }
        st.lock().unwrap().rank_badge_text.clear();
        return;
    }
    if !ctx.ui_exists(BADGE_PATH) {
        let _ = po_spawn_tree(ctx, RANK_ROOT, RANK_BADGE_SRC);
        st.lock().unwrap().rank_badge_text.clear();
    }
    if !ctx.ui_exists(BADGE_PATH) {
        return;
    }
    let need_update = st.lock().unwrap().rank_badge_text != label
        || ctx.ui_visible(BADGE_PATH) != Some(true);
    if need_update {
        let _ = ctx.ui_set_text(&format!("{BADGE_PATH}.text"), label);
        let _ = ctx.ui_set_visible(BADGE_PATH, true);
        st.lock().unwrap().rank_badge_text = label.to_string();
    }
}

/// 组名 → 列号（S=0 / A=1 / B=2）。
pub(crate) fn sab_col(group: &str, rank: i64) -> Option<usize> {
    let col = match group {
        "S" => 0,
        "A" => 1,
        "B" => 2,
        _ => return None,
    };
    // 组内名次 1..=6；越界的行没有槽位可放，直接不画（而不是挤到下一组去）。
    if !(1..=6).contains(&rank) {
        return None;
    }
    Some(col * 6 + (rank as usize - 1))
}

/// 填 SAB 三组的行。
///
/// ⚠️ 按 **组名 + 组内名次** 落位，不按服务端行序铺。按序号铺的话，某一组
/// 少一支（真队没凑够 6 支、或数据包没装时全是挂名队被过滤光）就会把后面
/// 两组整体上移，A 组的战绩显示在 S 组那一列里 —— 看上去完全正常，只是错位。
pub(crate) fn po_redraw_sab(ctx: &mut StableClient<'_>) {
    let shell = format!("{PO_UI_PATH}.panel");
    let (round, rows) = po_read_sab(ctx);
    let headers = sab_col_headers(round);
    for (i, hdr) in headers.iter().enumerate() {
        let hp = format!("{shell}.sab.colhead{i}.gname");
        if ctx.ui_exists(&hp) {
            let _ = ctx.ui_set_text(&hp, hdr);
        }
    }
    let _ = ctx.ui_set_text(SAB_TAG_PATH, sab_tab_label(round));
    let _ = ctx.ui_set_text(&format!("{shell}.header.sub"), sab_sub_text(round));
    let mut filled = [false; SAB_TOTAL_ROWS];
    for r in &rows {
        let rank: i64 = r.rank.parse().unwrap_or(-1);
        let Some(i) = sab_col(&r.group, rank) else {
            continue;
        };
        let base = format!("{shell}.sab.srow{i}");
        if !ctx.ui_exists(&format!("{base}.rank")) {
            continue; // 还没建出来
        }
        filled[i] = true;
        let _ = ctx.ui_set_visible(&base, true);
        let _ = ctx.ui_set_text(&format!("{base}.rank"), &r.rank);
        let _ = ctx.ui_set_text(
            &format!("{base}.name"),
            &ctx.team_name(r.team).unwrap_or_else(|| format!("#{}", r.team)),
        );
        let _ = ctx.ui_set_text(&format!("{base}.wl"), &format!("{}-{}", r.win, r.lose));
        let _ = ctx.ui_set_text(
            &format!("{base}.set"),
            &format!("{}-{}", r.set_win, r.set_lose),
        );
        // 按当前常规赛轮次（一/二/三轮）真实升降级/卡位赛/季后赛出线线上色。
        let color = sab_rank_color(round, &r.group, rank);
        let _ = ctx.ui_set_properties(
            &format!("{base}.rank"),
            &format!("label {{ @\"asset/base/style/main#label\"; color: {color}; }}"),
        );
        match ctx.record_get_string(RecordKindV1::Team, r.team, "logo") {
            Some(l) => {
                let lp = format!("{base}.logo_slot.logo");
                let _ = ctx.ui_set_team_logo(&lp, &l);
                let _ = ctx.ui_set_visible(&lp, true);
            }
            None => {
                let _ = ctx.ui_set_visible(&format!("{base}.logo_slot.logo"), false);
            }
        }
    }
    // 没有数据的槽位必须隐藏，否则会留着上一届的队名（页签切回来时最明显）。
    for (i, ok) in filled.iter().enumerate() {
        if !ok {
            let base = format!("{shell}.sab.srow{i}");
            if ctx.ui_exists(&base) {
                let _ = ctx.ui_set_visible(&base, false);
            }
        }
    }
}

pub(crate) fn rows_before_end_changed(st: &Arc<Mutex<PoState>>, rows0: usize) -> bool {
    let s = st.lock().unwrap();
    s.rows != rows0
        || s.rows < PO_ROWS
        || s.an_rows < AN_MAX_ROWS
        || s.sab_rows < SAB_TOTAL_ROWS
        || s.hon_hist_rows < HON_HIST_SLOTS
}

pub(crate) fn po_redraw(ctx: &mut StableClient<'_>, page: u8, st: &Arc<Mutex<PoState>>) {
    let shell = format!("{PO_UI_PATH}.panel");
    let p_idx = (page as usize).min(4);
    // 顶栏季后赛进度条仅在 `kpl_po_board` 变化时刷新。
    let po_board = ctx.save_get_string(PO_BOARD_KEY).unwrap_or_default();
    let header_sig = if po_board.is_empty() {
        "<empty>"
    } else {
        po_board.as_str()
    };
    let header_changed = st.lock().unwrap().header_po_sig != header_sig;
    if header_changed {
        let total_po = po_board
            .lines()
            .skip(1)
            .filter(|l| !l.trim().is_empty())
            .count()
            .max(15);
        let done = po_board
            .lines()
            .skip(1)
            .filter(|l| {
                l.split('\t')
                    .nth(4)
                    .and_then(|v| v.parse::<i64>().ok())
                    .map_or(false, |v| v >= 0)
            })
            .count();
        let state = if po_board.is_empty() {
            "季后赛尚未开始（45 场常规赛打完后生成 15 场对阵）".to_string()
        } else {
            format!("共 {total_po} 场 · 已结束 {done} 场 · 全部 BO7")
        };
        let _ = ctx.ui_set_text(&format!("{shell}.header.state"), &state);
        st.lock().unwrap().header_po_sig = header_sig.to_string();
    }

    // 仅重绘当前激活页，且按数据源签名跳过无变化刷新（1 秒周期刷新无变化时 0 UI 写入）。
    match page {
        0 => {
            let sig = format!(
                "{}|{}",
                st.lock().unwrap().sab_rows,
                ctx.save_get_string(SAB_BOARD_KEY).unwrap_or_default()
            );
            if st.lock().unwrap().page_sigs[p_idx] == sig {
                return;
            }
            po_redraw_sab(ctx);
            st.lock().unwrap().page_sigs[p_idx] = sig;
        }
        1 => {
            let (an_r, bmsg, bpend) = {
                let s = st.lock().unwrap();
                (s.an_rows, s.brk_msg.clone(), s.brk_pending)
            };
            let sig = format!(
                "{an_r}|{bpend}|{bmsg}|{}|{}|{}",
                ctx.save_get_string(ANNUAL_BOARD_KEY).unwrap_or_default(),
                ctx.save_get_string(QUAL_BOARD_KEY).unwrap_or_default(),
                ctx.save_get_string(BREAKER_BOARD_KEY).unwrap_or_default(),
            );
            if st.lock().unwrap().page_sigs[p_idx] == sig {
                return;
            }
            po_redraw_annual(ctx);
            po_redraw_qual(ctx, st);
            st.lock().unwrap().page_sigs[p_idx] = sig;
        }
        3 => {
            let (rp, rd, rmsg, rpend) = {
                let s = st.lock().unwrap();
                (s.rot_p_rows, s.rot_d_rows, s.rot_msg.clone(), s.rot_pending)
            };
            let sig = format!(
                "{rp}|{rd}|{rpend}|{rmsg}|{}|{}",
                ctx.save_get_string(ROT_BOARD_KEY).unwrap_or_default(),
                ctx.save_get_string(BAN5_MODE_KEY).unwrap_or_default(),
            );
            if st.lock().unwrap().page_sigs[p_idx] == sig {
                return;
            }
            po_redraw_rot(ctx, st);
            st.lock().unwrap().page_sigs[p_idx] = sig;
        }
        4 => {
            let (hr, hm, hsel) = {
                let s = st.lock().unwrap();
                (s.hon_hist_rows, s.hon_mode, s.hon_sel_id.clone())
            };
            let sig = format!(
                "{hr}|{hm}|{hsel}|{}",
                ctx.save_get_string(HONOR_BOARD_KEY).unwrap_or_default(),
            );
            if st.lock().unwrap().page_sigs[p_idx] == sig {
                return;
            }
            po_redraw_honors(ctx, st);
            st.lock().unwrap().page_sigs[p_idx] = sig;
        }
        _ => {
            let sig = format!("{}|{}", st.lock().unwrap().rows, po_board);
            if st.lock().unwrap().page_sigs[p_idx] == sig {
                return;
            }
            let cards: Vec<PoCard> = po_board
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
                // 当前必定处于季后赛对阵页（page == 2），卡片数增长时恢复对应槽位可见。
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
            st.lock().unwrap().page_sigs[p_idx] = sig;
        }
    }
}

