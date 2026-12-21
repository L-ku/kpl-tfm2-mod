use crate::*;

// ============================ 客户端：「KPL 颁奖盛典」全屏交互动画（v2.3.0） ============================
//
// 双层混合架构（100% 官方稳定 ABI + 全原生舞台/图标/音效素材）：
// 1. 无侵入式邀请函弹窗（`main.kpl_gala_inv`，仅在主界面且有未观看盛典时轻盈弹出，绝不和原版抢屏）；
// 2. 全屏颁奖舞台（`main.kpl_gala`，`z: 2450`）：
//      - 复用原生 `awards_bg`、`curtain_left`、`curtain_right`、`moderator`、`crown`、`coach` 与五路图标；
//      - 支持自定义队徽（`ui_set_team_logo`）与 FMVP / 分路王招牌英雄头像（`ui_set_champion_icon`）；
//      - 原生同款底部主持人打字机对话框（`text_typing` 音效 + 点击/空格快进与推进 + 自动播放 + ESC 跳过）；
// 3. `post_render` 实时光效粒子层（`z: 2520+`，关闭时 0 消耗）：
//      - 舞台双侧扫射聚光灯、揭晓瞬间金光爆发环与卡边流光、压轴幕满屏飘落金青彩带与多重礼花烟花；
// 4. 音频联动：入场切换 `Awards Ceremony` BGM，按幕播 `Applause` / `Crowd Cheer SFX` / `celebration_firework`，
//      退场与切档自动恢复 `management` BGM。

pub(crate) const GALA_ROOT_PATH: &str = "main.kpl_gala";
pub(crate) const GALA_INV_PATH: &str = "main.kpl_gala_inv";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum GalaSfxKind {
    None,
    Applause,
    Cheer,
    FinaleFirework,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct GalaGridItem {
    pub(crate) lane: usize,
    pub(crate) header: String,
    pub(crate) name: String,
    pub(crate) team_name: String,
    pub(crate) tid: usize,
    pub(crate) champ: String,
    pub(crate) stat: String,
    pub(crate) badge: String,
}

#[derive(Clone, Debug)]
pub(crate) struct GalaSlide {
    pub(crate) act_tag: String,
    pub(crate) title: String,
    pub(crate) subtitle: String,
    pub(crate) detail: String,
    pub(crate) speech: String,
    pub(crate) logo_tid: usize,
    pub(crate) champ: String,
    pub(crate) champ_caption: String,
    pub(crate) grid: Vec<GalaGridItem>,
    pub(crate) sfx: GalaSfxKind,
    pub(crate) is_opening: bool,
    pub(crate) is_finale: bool,
    pub(crate) auto_hold_ms: u64,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct GalaRuntime {
    pub(crate) active: bool,
    pub(crate) event_title: String,
    pub(crate) slides: Vec<GalaSlide>,
    pub(crate) slide_idx: usize,
    pub(crate) slide_elapsed_us: u64,
    pub(crate) total_elapsed_us: u64,
    pub(crate) typed_chars: usize,
    pub(crate) last_sfx_slide: usize,
    pub(crate) firework2_played: bool,
    pub(crate) auto_play: bool,
    pub(crate) rendered_slide: usize,
    pub(crate) last_typed_rendered: usize,
    pub(crate) last_auto_rendered: Option<bool>,
    pub(crate) curtain_done: bool,
    pub(crate) inv_shown_id: String,
    pub(crate) inv_dismissed: HashSet<String>,
}

/// 纯逻辑：由 `HonorEvent` 生成完整分幕颁奖盛典剧本（赛季盛典最多 8 幕 / 年度盛典 5 幕 / 国际杯 2 幕）。
pub(crate) fn build_gala_slides(ev: &HonorEvent) -> Vec<GalaSlide> {
    let mut slides = Vec::new();
    let is_annual = ev.kind == "annual";
    let is_cup = ev.kind == "cup";

    // 第 0 幕：开幕拉幕
    let open_speech = if is_annual {
        format!(
            "各位召唤师、俱乐部经理与现场观众晚上好！欢迎来到 {} 现场！今晚我们将共同盘点全年荣耀，揭晓年度最佳阵容、年度最佳俱乐部与年度最佳选手！",
            ev.title
        )
    } else if is_cup {
        format!(
            "欢迎来到 {} 荣耀颁奖典礼！历经高强度淘汰赛鏖战，世界之巅的冠军与总决赛 FMVP 即将登台加冕！",
            ev.title
        )
    } else {
        format!(
            "各位召唤师晚上好！欢迎来到 {} 赛季颁奖盛典！历经 S/A/B 三轮重分组与 15 场季后赛血战，今晚我们将依次揭晓五大分路王、最佳阵容、各项个人与团队殊荣，以及最终的总冠军与 FMVP！",
            ev.title
        )
    };
    slides.push(GalaSlide {
        act_tag: "盛典开幕".into(),
        title: ev.title.clone(),
        subtitle: if is_annual {
            "KPL ANNUAL GLORY AWARDS · 年度荣耀之夜".into()
        } else {
            "KPL SEASON AWARDS CEREMONY · 王者荣耀职业联赛颁奖盛典".into()
        },
        detail: "点击屏幕或按空格键推进下一幕 · 右上角可切换自动播放或按 ESC 随时退出".into(),
        speech: open_speech,
        logo_tid: ev.champ_tid,
        champ: String::new(),
        champ_caption: String::new(),
        grid: Vec::new(),
        sfx: GalaSfxKind::Applause,
        is_opening: true,
        is_finale: false,
        auto_hold_ms: 4200,
    });

    if is_annual {
        // 年度盛典 ①：年度总决赛冠军 & 年总 FMVP
        if !ev.champ_name.is_empty() {
            let ch_note = if ev.fmvp_champ.is_empty() {
                String::new()
            } else {
                format!("，总决赛招牌英雄「{}」技惊四座", ev.fmvp_champ)
            };
            slides.push(GalaSlide {
                act_tag: "年度总决赛".into(),
                title: format!("{}  ·  FMVP {}", ev.champ_name, ev.fmvp_name),
                subtitle: format!("{} 击败 {} 捧起年度总决赛金凤杯", ev.final_score, ev.runner_name),
                detail: ev.fmvp_stat.clone(),
                speech: format!(
                    "首先让我们重温年度终极决战！{} 以 {} 力克 {} 登顶年度总决赛，{} 荣膺年总 FMVP{}！",
                    ev.champ_name, ev.final_score, ev.runner_name, ev.fmvp_name, ch_note
                ),
                logo_tid: ev.champ_tid,
                champ: ev.fmvp_champ.clone(),
                champ_caption: "年总 FMVP 招牌".into(),
                grid: Vec::new(),
                sfx: GalaSfxKind::Cheer,
                is_opening: false,
                is_finale: false,
                auto_hold_ms: 5200,
            });
        }
        // 年度盛典 ②：年度最佳阵容（5 人一阵）
        let ann_grid: Vec<GalaGridItem> = (0..5)
            .filter_map(|lane| {
                ev.all_pro
                    .iter()
                    .find(|x| x.1 == lane)
                    .map(|(_, _, n, tid, tn, tg, sc, avg, wr)| GalaGridItem {
                        lane,
                        header: format!("年度最佳{}", LANE_NAMES_CN[lane]),
                        name: n.clone(),
                        team_name: tn.clone(),
                        tid: *tid,
                        champ: String::new(),
                        stat: format!("均分 {:.2} · {}%胜 · {}分", *avg as f64 / 100.0, wr, sc),
                        badge: format!("[{tg}]"),
                    })
            })
            .collect();
        if !ann_grid.is_empty() {
            let names: Vec<String> = ann_grid.iter().map(|g| g.name.clone()).collect();
            slides.push(GalaSlide {
                act_tag: "年度最佳阵容".into(),
                title: format!("{} KPL 年度最佳阵容（一阵）", ev.year),
                subtitle: "全年春、夏双赛综合表现最耀眼的五路王者".into(),
                detail: String::new(),
                speech: format!(
                    "接下来揭晓 {} 年度最佳阵容！五路入选选手分别是：{}！让我们把掌声送给代表本年度最高水准的五位王者！",
                    ev.year,
                    names.join("、")
                ),
                logo_tid: usize::MAX,
                champ: String::new(),
                champ_caption: String::new(),
                grid: ann_grid,
                sfx: GalaSfxKind::Applause,
                is_opening: false,
                is_finale: false,
                auto_hold_ms: 5600,
            });
        }
        // 年度盛典 ③：年度最佳俱乐部 + 年度最佳新秀
        if !ev.darkhorse_team.is_empty() || !ev.rookie_name.is_empty() {
            slides.push(GalaSlide {
                act_tag: "年度团队 & 新星".into(),
                title: format!("年度最佳俱乐部：{}", ev.darkhorse_team),
                subtitle: if ev.rookie_name.is_empty() {
                    ev.darkhorse_note.clone()
                } else {
                    format!("年度最佳新秀：{}（{}）", ev.rookie_name, ev.rookie_team)
                },
                detail: format!("{}\n{}", ev.darkhorse_note, ev.rookie_stat),
                speech: format!(
                    "恭喜 {} 凭借全年稳定统治力斩获「{} 年度最佳俱乐部」！同时祝贺 {}（{}）摘得「年度最佳新秀」，未来属于新生代！",
                    ev.darkhorse_team, ev.year, ev.rookie_name, ev.rookie_team
                ),
                logo_tid: ev.darkhorse_tid,
                champ: String::new(),
                champ_caption: String::new(),
                grid: Vec::new(),
                sfx: GalaSfxKind::Applause,
                is_opening: false,
                is_finale: false,
                auto_hold_ms: 5000,
            });
        }
        // 年度盛典 ④：压轴 —— 年度最佳选手 (Player of the Year)
        slides.push(GalaSlide {
            act_tag: "压轴大赏 · 年度最佳选手".into(),
            title: if ev.reg_mvp_name.is_empty() {
                ev.fmvp_name.clone()
            } else {
                ev.reg_mvp_name.clone()
            },
            subtitle: format!(
                "{}  ·  {} KPL 年度最佳选手 (Player of the Year)",
                if ev.reg_mvp_team.is_empty() { &ev.fmvp_team } else { &ev.reg_mvp_team },
                ev.year
            ),
            detail: ev.reg_mvp_stat.clone(),
            speech: format!(
                "今晚最高荣耀揭晓！恭喜 {} 选手 {} 荣膺「{} KPL 年度最佳选手」！这一年属于你的传奇将被永久铭刻在 KPL 荣誉殿堂！",
                if ev.reg_mvp_team.is_empty() { &ev.fmvp_team } else { &ev.reg_mvp_team },
                if ev.reg_mvp_name.is_empty() { &ev.fmvp_name } else { &ev.reg_mvp_name },
                ev.year
            ),
            logo_tid: if ev.reg_mvp_tid != usize::MAX { ev.reg_mvp_tid } else { ev.fmvp_tid },
            champ: if !ev.reg_mvp_champ.is_empty() {
                ev.reg_mvp_champ.clone()
            } else {
                ev.fmvp_champ.clone()
            },
            champ_caption: "年度代表英雄".into(),
            grid: Vec::new(),
            sfx: GalaSfxKind::FinaleFirework,
            is_opening: false,
            is_finale: true,
            auto_hold_ms: 7000,
        });
        return slides;
    }

    if is_cup {
        // 国际杯压轴幕：冠军 & FMVP
        slides.push(GalaSlide {
            act_tag: "总冠军 & FMVP".into(),
            title: format!("{}  ·  FMVP {}", ev.champ_name, ev.fmvp_name),
            subtitle: format!("{} 击败 {} 问鼎 {}", ev.final_score, ev.runner_name, ev.title),
            detail: ev.fmvp_stat.clone(),
            speech: format!(
                "全场欢呼！恭喜 {} 以 {} 战胜 {} 勇夺 {} 冠军！核心大将 {} 凭借惊艳发挥当选赛事 FMVP！",
                ev.champ_name, ev.final_score, ev.runner_name, ev.title, ev.fmvp_name
            ),
            logo_tid: ev.champ_tid,
            champ: ev.fmvp_champ.clone(),
            champ_caption: "FMVP 招牌英雄".into(),
            grid: Vec::new(),
            sfx: GalaSfxKind::FinaleFirework,
            is_opening: false,
            is_finale: true,
            auto_hold_ms: 6800,
        });
        return slides;
    }

    // ---- KPL 春/夏季赛完整 6~7 幕颁奖盛典 ----
    // 幕 1：五大分路王
    if !ev.lane_kings.is_empty() {
        let grid: Vec<GalaGridItem> = (0..5)
            .filter_map(|lane| {
                ev.lane_kings
                    .iter()
                    .find(|x| x.0 == lane)
                    .map(|(_, n, tid, tn, tg, ch, sum)| GalaGridItem {
                        lane,
                        header: LANE_KING_TITLES[lane].into(),
                        name: n.clone(),
                        team_name: tn.clone(),
                        tid: *tid,
                        champ: ch.clone(),
                        stat: sum.clone(),
                        badge: format!("[{tg}]"),
                    })
            })
            .collect();
        let names: Vec<String> = grid.iter().map(|g| g.name.clone()).collect();
        slides.push(GalaSlide {
            act_tag: "五大分路王".into(),
            title: format!("{} 五大分路王", ev.title),
            subtitle: "对抗路 · 打野 · 中路 · 发育路 · 游走  分路专属指标综合第一".into(),
            detail: String::new(),
            speech: format!(
                "首先揭晓的是「KPL 五大分路王」！本赛季在各自位置打出统治级表现的五位分路之王是：{}！",
                names.join("、")
            ),
            logo_tid: usize::MAX,
            champ: String::new(),
            champ_caption: String::new(),
            grid,
            sfx: GalaSfxKind::Applause,
            is_opening: false,
            is_finale: false,
            auto_hold_ms: 5600,
        });
    }

    // 幕 2：KPL 最佳一阵（5 人）
    let first_team: Vec<GalaGridItem> = (0..5)
        .filter_map(|lane| {
            ev.all_pro
                .iter()
                .find(|x| x.0 == 1 && x.1 == lane)
                .map(|(_, _, n, tid, tn, tg, sc, avg, wr)| GalaGridItem {
                    lane,
                    header: format!("一阵 · {}", LANE_NAMES_CN[lane]),
                    name: n.clone(),
                    team_name: tn.clone(),
                    tid: *tid,
                    champ: String::new(),
                    stat: format!("均分 {:.2} · {}%胜 · 加权{}分", *avg as f64 / 100.0, wr, sc),
                    badge: format!("[{tg}]"),
                })
        })
        .collect();
    if !first_team.is_empty() {
        let names: Vec<String> = first_team.iter().map(|g| g.name.clone()).collect();
        slides.push(GalaSlide {
            act_tag: "KPL 最佳阵容一阵".into(),
            title: format!("{} 最佳阵容一阵", ev.title),
            subtitle: "全 18 队三轮含卡位赛加权评选（S×1.15 / A×1.00 / B×0.85）".into(),
            detail: String::new(),
            speech: format!(
                "下面公布 {} 最佳阵容一阵！他们是：{}！二阵与三阵完整名单已同步载入荣誉殿堂与联赛纪录！",
                ev.title,
                names.join("、")
            ),
            logo_tid: usize::MAX,
            champ: String::new(),
            champ_caption: String::new(),
            grid: first_team,
            sfx: GalaSfxKind::Applause,
            is_opening: false,
            is_finale: false,
            auto_hold_ms: 5400,
        });
    }

    // 幕 3：特别荣誉（最佳新秀 + 最佳突破战队 + 最佳主教练）
    if !ev.coach_name.is_empty() || !ev.rookie_name.is_empty() || !ev.darkhorse_team.is_empty() {
        let player_cheer = if ev.coach_is_player {
            "特别祝贺您——作为本队掌舵人，您的排兵布阵赢得了全联盟的最高敬意！"
        } else {
            "让我们把掌声送给最佳新秀、超级黑马战队与最佳主教练！"
        };
        slides.push(GalaSlide {
            act_tag: "特别荣誉 · 新秀 / 黑马 / 主教练".into(),
            title: if !ev.coach_name.is_empty() {
                format!(
                    "最佳主教练：{}（{}）{}",
                    ev.coach_name,
                    ev.coach_team,
                    if ev.coach_is_player { " ★" } else { "" }
                )
            } else {
                format!("最佳突破战队：{}", ev.darkhorse_team)
            },
            subtitle: format!(
                "最佳新秀：{}（{}）  |  突破战队：{}",
                if ev.rookie_name.is_empty() { "-" } else { &ev.rookie_name },
                if ev.rookie_team.is_empty() { "-" } else { &ev.rookie_team },
                if ev.darkhorse_team.is_empty() { "-" } else { &ev.darkhorse_team }
            ),
            detail: format!("{}  ·  {}", ev.darkhorse_note, ev.coach_note),
            speech: format!(
                "接下来颁发三项重磅特别奖：最佳新秀归属 {}（{}）；本季最大黑马「最佳突破战队」属于 {}（{}）；最佳主教练荣归 {} 的 {}！{}",
                ev.rookie_name,
                ev.rookie_team,
                ev.darkhorse_team,
                ev.darkhorse_note,
                ev.coach_team,
                ev.coach_name,
                player_cheer
            ),
            logo_tid: if ev.coach_tid != usize::MAX { ev.coach_tid } else { ev.darkhorse_tid },
            champ: String::new(),
            champ_caption: String::new(),
            grid: Vec::new(),
            sfx: GalaSfxKind::Applause,
            is_opening: false,
            is_finale: false,
            auto_hold_ms: 5600,
        });
    }

    // 幕 4：KPL 常规赛 MVP
    if !ev.reg_mvp_name.is_empty() {
        slides.push(GalaSlide {
            act_tag: "KPL 常规赛 MVP".into(),
            title: format!("{}  ·  {}", ev.reg_mvp_name, ev.reg_mvp_team),
            subtitle: ev.reg_mvp_stat.clone(),
            detail: format!("Top 3 候选：{}", ev.reg_mvp_top3),
            speech: format!(
                "全场灯光聚焦！荣获 {} 常规赛 MVP 的选手是——来自 {} 的 {}！他在三轮重分组与卡位赛中交出了极具含金量的答卷！",
                ev.title, ev.reg_mvp_team, ev.reg_mvp_name
            ),
            logo_tid: ev.reg_mvp_tid,
            champ: ev.reg_mvp_champ.clone(),
            champ_caption: "常规赛招牌".into(),
            grid: Vec::new(),
            sfx: GalaSfxKind::Cheer,
            is_opening: false,
            is_finale: false,
            auto_hold_ms: 5400,
        });
    }

    // 幕 5：KPL 季后赛 MVP（全 15 场）
    if !ev.po_mvp_name.is_empty() {
        slides.push(GalaSlide {
            act_tag: "KPL 季后赛 MVP（全 15 场）".into(),
            title: format!("{}  ·  {}", ev.po_mvp_name, ev.po_mvp_team),
            subtitle: ev.po_mvp_stat.clone(),
            detail: "横跨胜者组与败者组全部 15 场 BO7 完整统计".into(),
            speech: format!(
                "季后赛是属于大心脏先生的舞台！横跨 15 场 BO7 鏖战，{} 的 {} 以最强的系列赛统治力荣膺「KPL 季后赛 MVP」！",
                ev.po_mvp_team, ev.po_mvp_name
            ),
            logo_tid: ev.po_mvp_tid,
            champ: ev.po_mvp_champ.clone(),
            champ_caption: "季后赛招牌".into(),
            grid: Vec::new(),
            sfx: GalaSfxKind::Cheer,
            is_opening: false,
            is_finale: false,
            auto_hold_ms: 5200,
        });
    }

    // 幕 6（压轴）：总冠军 & 总决赛 FMVP（含招牌英雄！）
    if !ev.champ_name.is_empty() {
        let ch_phrase = if ev.fmvp_champ.is_empty() {
            String::new()
        } else {
            format!("，招牌英雄「{}」载入史册", ev.fmvp_champ)
        };
        slides.push(GalaSlide {
            act_tag: "压轴加冕 · 总冠军 & 总决赛 FMVP".into(),
            title: format!("{}  ·  FMVP {}", ev.champ_name, ev.fmvp_name),
            subtitle: format!("总决赛 {} 击败 亚军 {}  ·  捧起银龙杯", ev.final_score, ev.runner_name),
            detail: format!(
                "{}  ·  冠军奖金 {} 万元已入账俱乐部财务明细",
                ev.fmvp_stat,
                yi_to_wan(PRIZE_BY_RANK[0])
            ),
            speech: format!(
                "金色雨为王者落下！恭喜 {} 以 {} 战胜 {} 夺得 {} 总冠军！同时祝贺 {} 荣膺总决赛 FMVP{}！让我们共同致敬新科王者！",
                ev.champ_name,
                ev.final_score,
                ev.runner_name,
                ev.title,
                ev.fmvp_name,
                ch_phrase
            ),
            logo_tid: ev.champ_tid,
            champ: ev.fmvp_champ.clone(),
            champ_caption: "FMVP 招牌英雄".into(),
            grid: Vec::new(),
            sfx: GalaSfxKind::FinaleFirework,
            is_opening: false,
            is_finale: true,
            auto_hold_ms: 7200,
        });
    }

    slides
}

/// 邀请函轻量化弹窗（仅在主界面出现，右下角上方悬浮，不遮挡主要按钮）。
pub(crate) const GALA_INV_SRC: &str = r#"
kpl_gala_inv:color {
  anchor_x: 1;
  pivot_x: 1;
  anchor_y: 1;
  pivot_y: 1;
  x: -28px;
  y: -76px;
  width: 416px;
  height: 132px;
  z: 2350;
  color: #141724f5;
  rounding: Uniform { rounding: 10; }

  #bar:color {
    x: 0px;
    y: 0px;
    width: 416px;
    height: 4px;
    color: #d4af37ff;
    rounding: Uniform { rounding: 2; }
    ignore_event: true;
  }

  #crown:image {
    x: 16px;
    y: 16px;
    width: 24px;
    height: 24px;
    source: "asset/base/ui/icons/crown";
    ignore_event: true;
  }

  #ttl:label {
    @"asset/base/style/main#bold_label";
    x: 48px;
    y: 14px;
    width: 350px;
    height: 28px;
    size: 16;
    color: #ffd76aff;
    align_x: Left;
    align_y: Center;
    text: "KPL 颁奖盛典邀请函";
    ignore_event: true;
  }

  #desc:label {
    @"asset/base/style/main#label";
    x: 16px;
    y: 44px;
    width: 384px;
    height: 32px;
    size: 13;
    color: #e2e8f0ff;
    align_x: Left;
    align_y: Center;
    text: "";
    ignore_event: true;
  }

  #attend:color_icon_button {
    @"asset/base/style/main#secondary_button";
    x: 16px;
    y: 84px;
    width: 214px;
    height: 36px;
    btn: {
      color: #d4af37ff;
      hover: { color: #ffe58fff; }
    }
    text: {
      text: "立刻出席盛典";
      font: "asset/base/font/set/bold";
      size: 14;
      color: #11131cff;
      align_x: Center;
      align_y: Center;
    }
  }

  #later:color_icon_button {
    @"asset/base/style/main#secondary_button";
    x: 240px;
    y: 84px;
    width: 160px;
    height: 36px;
    text: {
      text: "稍后观看";
      font: "asset/base/font/set/bold";
      size: 13;
      align_x: Center;
      align_y: Center;
    }
  }
}
"#;

/// 全屏「KPL 颁奖盛典」舞台 UI 树（复用原生舞台背景、开幕双幕、主持人与五路图标）。
///
/// ⚠️ 仅根节点 `kpl_gala` 声明 `z: 2450`，所有子节点靠声明顺序分层，绝不写 `z:` 且无双斜杠注释。
pub(crate) fn gala_stage_src() -> String {
    let mut s = String::from(
        r#"
kpl_gala:empty {
  width: 100%;
  height: 100%;
  z: 2450;
  visible: false;

  #bg:image {
    width: 100%;
    height: 100%;
    source: "asset/base/sprite/awards/awards_bg";
    ignore_event: true;
  }

  #dim:color {
    width: 100%;
    height: 100%;
    color: #080a12aa;
    ignore_event: true;
  }

  #tap_next:color_icon_button {
    width: 100%;
    height: 100%;
    btn: { color: #00000000; }
    text: { text: ""; }
  }

  #topbar:color {
    x: 0px;
    y: 0px;
    width: 100%;
    height: 64px;
    color: #0d0f18cc;
    ignore_event: true;

    #gold_line:color {
      anchor_y: 1;
      pivot_y: 1;
      width: 100%;
      height: 2px;
      color: #d4af3799;
      ignore_event: true;
    }

    #crown:image {
      x: 28px;
      y: 18px;
      width: 28px;
      height: 28px;
      source: "asset/base/ui/icons/crown";
      ignore_event: true;
    }

    #ev_name:label {
      @"asset/base/style/main#bold_label";
      x: 68px;
      y: 12px;
      width: 720px;
      height: 40px;
      size: 22;
      color: #ffd76aff;
      align_x: Left;
      align_y: Center;
      text: "KPL 颁奖盛典";
      ignore_event: true;
    }

    #progress:label {
      @"asset/base/style/main#bold_label";
      x: 820px;
      y: 12px;
      width: 260px;
      height: 40px;
      size: 16;
      color: #94a3b8ff;
      align_x: Center;
      align_y: Center;
      text: "";
      ignore_event: true;
    }
  }

  #auto_btn:color_icon_button {
    @"asset/base/style/main#secondary_button";
    anchor_x: 1;
    pivot_x: 1;
    x: -368px;
    y: 14px;
    width: 152px;
    height: 36px;
    text: {
      text: "自动播放：开";
      font: "asset/base/font/set/bold";
      size: 14;
      align_x: Center;
      align_y: Center;
    }
  }

  #next_btn:color_icon_button {
    @"asset/base/style/main#secondary_button";
    anchor_x: 1;
    pivot_x: 1;
    x: -206px;
    y: 14px;
    width: 150px;
    height: 36px;
    text: {
      text: "下一幕";
      font: "asset/base/font/set/bold";
      size: 14;
      align_x: Center;
      align_y: Center;
    }
  }

  #skip_btn:color_icon_button {
    @"asset/base/style/main#secondary_button";
    anchor_x: 1;
    pivot_x: 1;
    x: -28px;
    y: 14px;
    width: 166px;
    height: 36px;
    text: {
      text: "跳过盛典 (ESC)";
      font: "asset/base/font/set/bold";
      size: 14;
      align_x: Center;
      align_y: Center;
    }
  }

  #hero_card:color {
    anchor_x: 0.5;
    pivot_x: 0.5;
    y: 148px;
    width: 1120px;
    height: 430px;
    color: #111420ee;
    rounding: Uniform { rounding: 14; }
    ignore_event: true;

    #top_accent:color {
      width: 1120px;
      height: 5px;
      color: #d4af37ff;
      rounding: Uniform { rounding: 3; }
      ignore_event: true;
    }

    #act_badge:color {
      anchor_x: 0.5;
      pivot_x: 0.5;
      y: 26px;
      width: 360px;
      height: 36px;
      color: #2b2210ff;
      rounding: Uniform { rounding: 18; }
      ignore_event: true;

      #txt:label {
        @"asset/base/style/main#bold_label";
        width: 360px;
        height: 36px;
        size: 16;
        color: #ffd76aff;
        align_x: Center;
        align_y: Center;
        text: "";
        ignore_event: true;
      }
    }

    #logo_slot:color {
      x: 56px;
      y: 120px;
      width: 144px;
      height: 144px;
      color: #191d2eff;
      rounding: Uniform { rounding: 16; }
      ignore_event: true;

      #logo:image {
        width: 116px;
        height: 116px;
        anchor_x: 0.5;
        pivot_x: 0.5;
        anchor_y: 0.5;
        pivot_y: 0.5;
        ignore_event: true;
      }
    }

    #champ_slot:color {
      x: 920px;
      y: 120px;
      width: 144px;
      height: 144px;
      color: #191d2eff;
      rounding: Uniform { rounding: 16; }
      ignore_event: true;

      #cicon:image {
        width: 116px;
        height: 116px;
        anchor_x: 0.5;
        pivot_x: 0.5;
        anchor_y: 0.5;
        pivot_y: 0.5;
        ignore_event: true;
      }
    }

    #champ_cap:label {
      @"asset/base/style/main#bold_label";
      x: 904px;
      y: 272px;
      width: 176px;
      height: 24px;
      size: 13;
      color: #ffd76aff;
      align_x: Center;
      align_y: Center;
      text: "";
      ignore_event: true;
    }

    #main_title:label {
      @"asset/base/style/main#bold_label";
      anchor_x: 0.5;
      pivot_x: 0.5;
      y: 110px;
      width: 680px;
      height: 64px;
      size: 38;
      color: #ffffffff;
      align_x: Center;
      align_y: Center;
      text: "";
      ignore_event: true;
    }

    #sub_title:label {
      @"asset/base/style/main#bold_label";
      anchor_x: 0.5;
      pivot_x: 0.5;
      y: 186px;
      width: 680px;
      height: 42px;
      size: 20;
      color: #37d5b3ff;
      align_x: Center;
      align_y: Center;
      text: "";
      ignore_event: true;
    }

    #detail:label {
      @"asset/base/style/main#label";
      anchor_x: 0.5;
      pivot_x: 0.5;
      y: 244px;
      width: 680px;
      height: 120px;
      size: 17;
      color: #cbd5e1ff;
      align_x: Center;
      align_y: Top;
      text: "";
      ignore_event: true;
    }
  }

  #grid5:empty {
    anchor_x: 0.5;
    pivot_x: 0.5;
    y: 132px;
    width: 1520px;
    height: 460px;
    visible: false;
    ignore_event: true;

    #gtitle:label {
      @"asset/base/style/main#bold_label";
      anchor_x: 0.5;
      pivot_x: 0.5;
      y: 0px;
      width: 960px;
      height: 44px;
      size: 28;
      color: #ffd76aff;
      align_x: Center;
      align_y: Center;
      text: "";
      ignore_event: true;
    }

    #gsub:label {
      @"asset/base/style/main#label";
      anchor_x: 0.5;
      pivot_x: 0.5;
      y: 44px;
      width: 960px;
      height: 26px;
      size: 15;
      color: #94a3b8ff;
      align_x: Center;
      align_y: Center;
      text: "";
      ignore_event: true;
    }
"#,
    );

    // 5 路颁奖卡片（五大分路王 / 最佳阵容一阵）
    for lane in 0..5 {
        let cx = lane * 308;
        let icon = LANE_ICON_PATHS[lane];
        s.push_str(&format!(
            r#"
    #g{lane}:color {{
      x: {cx}px;
      y: 84px;
      width: 288px;
      height: 364px;
      color: #111420ee;
      rounding: Uniform {{ rounding: 12; }}
      ignore_event: true;

      #bar:color {{
        width: 288px;
        height: 4px;
        color: #d4af37ff;
        ignore_event: true;
      }}

      #lic:image {{
        x: 16px;
        y: 16px;
        width: 26px;
        height: 26px;
        source: "{icon}";
        ignore_event: true;
      }}

      #hdr:label {{
        @"asset/base/style/main#bold_label";
        x: 48px;
        y: 14px;
        width: 174px;
        height: 30px;
        size: 15;
        color: #ffd76aff;
        align_x: Left;
        align_y: Center;
        text: "";
        ignore_event: true;
      }}

      #bdg:label {{
        @"asset/base/style/main#bold_label";
        x: 224px;
        y: 14px;
        width: 50px;
        height: 30px;
        size: 13;
        color: #37d5b3ff;
        align_x: Right;
        align_y: Center;
        text: "";
        ignore_event: true;
      }}

      #lslot:color {{
        x: 34px;
        y: 66px;
        width: 96px;
        height: 96px;
        color: #191d2eff;
        rounding: Uniform {{ rounding: 12; }}
        ignore_event: true;

        #logo:image {{
          width: 78px;
          height: 78px;
          anchor_x: 0.5;
          pivot_x: 0.5;
          anchor_y: 0.5;
          pivot_y: 0.5;
          ignore_event: true;
        }}
      }}

      #cslot:color {{
        x: 158px;
        y: 66px;
        width: 96px;
        height: 96px;
        color: #191d2eff;
        rounding: Uniform {{ rounding: 12; }}
        ignore_event: true;

        #cicon:image {{
          width: 80px;
          height: 80px;
          anchor_x: 0.5;
          pivot_x: 0.5;
          anchor_y: 0.5;
          pivot_y: 0.5;
          ignore_event: true;
        }}
      }}

      #nm:label {{
        @"asset/base/style/main#bold_label";
        x: 14px;
        y: 184px;
        width: 260px;
        height: 40px;
        size: 26;
        color: #ffffffff;
        align_x: Center;
        align_y: Center;
        text: "";
        ignore_event: true;
      }}

      #tm:label {{
        @"asset/base/style/main#bold_label";
        x: 14px;
        y: 228px;
        width: 260px;
        height: 28px;
        size: 16;
        color: #37d5b3ff;
        align_x: Center;
        align_y: Center;
        text: "";
        ignore_event: true;
      }}

      #st:label {{
        @"asset/base/style/main#label";
        x: 16px;
        y: 266px;
        width: 256px;
        height: 82px;
        size: 13;
        color: #cbd5e1ff;
        align_x: Center;
        align_y: Top;
        text: "";
        ignore_event: true;
      }}
    }}
"#
        ));
    }
    s.push_str("  }\n");

    // 底部原生同款主持人对话框 + 开幕左右大幕（大幕放最上面覆盖舞台并滑开）
    s.push_str(
        r#"
  #log:color {
    width: 1872px;
    height: 248px;
    anchor_x: 0.5;
    pivot_x: 0.5;
    anchor_y: 1;
    pivot_y: 1;
    y: -34px;
    color: #161721f7;
    rounding: Uniform { rounding: 12; }
    ignore_event: true;

    #face_slot:color {
      width: 196px;
      height: 196px;
      color: #1d1f2cff;
      x: 24px;
      y: 24px;
      rounding: Uniform { rounding: 8; }
      ignore_event: true;

      #face:image {
        width: 120px;
        height: 180px;
        anchor_x: 0.5;
        pivot_x: 0.5;
        anchor_y: 1;
        pivot_y: 1;
        y: -8px;
        source: "asset/base/sprite/awards/moderator";
        ignore_event: true;
      }
    }

    #contents:empty {
      width: 1604px;
      height: 200px;
      x: 244px;
      y: 24px;
      ignore_event: true;

      #name:label {
        @"asset/base/style/main#bold_label";
        width: 1604px;
        height: 36px;
        y: 4px;
        size: 30;
        color: #ffd76aff;
        text: "KPL 颁奖盛典 · 主持人";
        align_y: Center;
        ignore_event: true;
      }

      #line:color {
        y: 48px;
        height: 1px;
        width: 1604px;
        color: #4a4c56ff;
        ignore_event: true;
      }

      #text:label {
        @"asset/base/style/main#label";
        y: 60px;
        width: 1604px;
        height: 112px;
        size: 23;
        color: #f8fafcff;
        text: "";
        align_x: Left;
        align_y: Top;
        ignore_event: true;
      }

      #hint:label {
        @"asset/base/style/main#bold_label";
        anchor_x: 1;
        pivot_x: 1;
        anchor_y: 1;
        pivot_y: 1;
        x: -8px;
        y: -4px;
        width: 360px;
        height: 24px;
        size: 14;
        color: #ffd76aff;
        align_x: Right;
        align_y: Center;
        text: "点击屏幕 / 空格键继续 ▾";
        ignore_event: true;
      }
    }
  }

  #curtain_l:image {
    x: 0px;
    y: 0px;
    width: 960px;
    height: 1080px;
    source: "asset/base/sprite/awards/curtain_left";
    ignore_event: true;
  }

  #curtain_r:image {
    x: 960px;
    y: 0px;
    width: 960px;
    height: 1080px;
    source: "asset/base/sprite/awards/curtain_right";
    ignore_event: true;
  }
}
"#
    );
    s
}

/// 启动指定荣誉事件的「KPL 颁奖盛典」全屏交互动画。
pub(crate) fn gala_start_for_event(
    ctx: &mut StableClient<'_>,
    st: &Arc<Mutex<PoState>>,
    event_id: &str,
) {
    let evs = po_read_honor_events(ctx);
    let Some(ev) = evs.into_iter().find(|e| e.id == event_id) else {
        return;
    };
    let slides = build_gala_slides(&ev);
    if slides.is_empty() {
        return;
    }
    let _ = ctx.send_command("kpl.gala.seen", event_id.as_bytes());
    {
        let mut s = st.lock().unwrap();
        s.gala = GalaRuntime {
            active: true,
            event_title: ev.title.clone(),
            slides,
            slide_idx: 0,
            slide_elapsed_us: 0,
            total_elapsed_us: 0,
            typed_chars: 0,
            last_sfx_slide: usize::MAX,
            firework2_played: false,
            auto_play: true,
            rendered_slide: usize::MAX,
            last_typed_rendered: usize::MAX,
            last_auto_rendered: None,
            curtain_done: false,
            inv_shown_id: String::new(),
            inv_dismissed: s.gala.inv_dismissed.clone(),
        };
        s.gala.inv_dismissed.insert(ev.id);
    }
    if ctx.ui_exists(GALA_INV_PATH) {
        let _ = ctx.ui_set_visible(GALA_INV_PATH, false);
    }
    let _ = ctx.play_bgm(&["asset/base/sound/bgm/Awards Ceremony"]);
}

/// 关闭「KPL 颁奖盛典」并恢复主界面日常 BGM。
pub(crate) fn gala_close(ctx: &mut StableClient<'_>, st: &Arc<Mutex<PoState>>) {
    let was_active = {
        let mut s = st.lock().unwrap();
        let w = s.gala.active;
        s.gala.active = false;
        s.gala.slides.clear();
        s.gala.rendered_slide = usize::MAX;
        s.gala.last_typed_rendered = usize::MAX;
        s.gala.last_auto_rendered = None;
        w
    };
    if ctx.ui_exists(GALA_ROOT_PATH) {
        let _ = ctx.ui_set_visible(GALA_ROOT_PATH, false);
    }
    if was_active {
        let _ = ctx.play_bgm(&["asset/base/sound/bgm/management"]);
    }
}

/// 推进盛典：若当前幕打字机未播完则瞬间显示全文，否则进入下一幕；最后一幕则优雅落幕。
pub(crate) fn gala_advance(ctx: &mut StableClient<'_>, st: &Arc<Mutex<PoState>>) {
    let should_close = {
        let mut s = st.lock().unwrap();
        if !s.gala.active {
            return;
        }
        let Some(sl) = s.gala.slides.get(s.gala.slide_idx) else {
            s.gala.active = false;
            return;
        };
        let total_chars = sl.speech.chars().count();
        if s.gala.typed_chars < total_chars {
            s.gala.typed_chars = total_chars;
            false
        } else if s.gala.slide_idx + 1 < s.gala.slides.len() {
            s.gala.slide_idx += 1;
            s.gala.slide_elapsed_us = 0;
            s.gala.typed_chars = 0;
            s.gala.firework2_played = false;
            false
        } else {
            true
        }
    };
    if should_close {
        gala_close(ctx, st);
    }
}

fn gala_ensure_ui(ctx: &mut StableClient<'_>, st: &Arc<Mutex<PoState>>) {
    if !ctx.ui_exists(GALA_ROOT_PATH) {
        if po_spawn_tree(ctx, "main", &gala_stage_src()) {
            po_unbind_under(st, GALA_ROOT_PATH);
            st.lock().unwrap().gala.rendered_slide = usize::MAX;
        }
    }
    if !ctx.ui_exists(GALA_ROOT_PATH) {
        return;
    }
    let bind_btn = |ctx: &mut StableClient<'_>,
                    st: &Arc<Mutex<PoState>>,
                    path: &str,
                    action: u8| {
        if st.lock().unwrap().bound.contains(path) || !ctx.ui_exists(path) {
            return;
        }
        let last = Arc::new(AtomicU64::new(u64::MAX));
        let st2 = st.clone();
        let run = move |c: &mut StableClient<'_>| {
            let f = {
                let mut s = st2.lock().unwrap();
                s.events = s.events.saturating_add(1);
                s.frames
            };
            if !po_press_is_new(last.load(Ordering::SeqCst), f) {
                return;
            }
            last.store(f, Ordering::SeqCst);
            match action {
                0 => gala_advance(c, &st2),
                1 => {
                    let mut s = st2.lock().unwrap();
                    s.gala.auto_play = !s.gala.auto_play;
                }
                _ => gala_close(c, &st2),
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
        st.lock().unwrap().bound.insert(path.to_string());
    };
    bind_btn(ctx, st, &format!("{GALA_ROOT_PATH}.tap_next"), 0);
    bind_btn(ctx, st, &format!("{GALA_ROOT_PATH}.next_btn"), 0);
    bind_btn(ctx, st, &format!("{GALA_ROOT_PATH}.auto_btn"), 1);
    bind_btn(ctx, st, &format!("{GALA_ROOT_PATH}.skip_btn"), 2);
}

fn gala_ensure_invite(ctx: &mut StableClient<'_>, st: &Arc<Mutex<PoState>>) {
    if !ctx.ui_exists(GALA_INV_PATH) {
        if po_spawn_tree(ctx, "main", GALA_INV_SRC) {
            po_unbind_under(st, GALA_INV_PATH);
        }
    }
    if !ctx.ui_exists(GALA_INV_PATH) {
        return;
    }
    for (suffix, accept) in [("attend", true), ("later", false)] {
        let path = format!("{GALA_INV_PATH}.{suffix}");
        if st.lock().unwrap().bound.contains(&path) || !ctx.ui_exists(&path) {
            continue;
        }
        let last = Arc::new(AtomicU64::new(u64::MAX));
        let st2 = st.clone();
        let run = move |c: &mut StableClient<'_>| {
            let f = {
                let mut s = st2.lock().unwrap();
                s.events = s.events.saturating_add(1);
                s.frames
            };
            if !po_press_is_new(last.load(Ordering::SeqCst), f) {
                return;
            }
            last.store(f, Ordering::SeqCst);
            let eid = st2.lock().unwrap().gala.inv_shown_id.clone();
            if eid.is_empty() {
                return;
            }
            let _ = c.send_command("kpl.gala.seen", eid.as_bytes());
            st2.lock().unwrap().gala.inv_dismissed.insert(eid.clone());
            let _ = c.ui_set_visible(GALA_INV_PATH, false);
            if accept {
                gala_start_for_event(c, &st2, &eid);
            }
        };
        let r1 = run.clone();
        let _ = ctx.ui_register_click(&path, "", move |c| r1(c));
        let r2 = run;
        let _ = ctx.ui_register_path_events(&path, move |c| {
            if c.ui_current_event()
                .map_or(true, |e| e.kind == Some(UiEventKindV1::Click))
            {
                r2(c);
            }
        });
        st.lock().unwrap().bound.insert(path);
    }
}

/// 每帧主更新入口（挂在 `PoExt::post_update`）：处理邀请函弹出、全屏盛典状态机、拉幕与打字机字幕。
pub(crate) fn gala_tick(ctx: &mut StableClient<'_>, st: &Arc<Mutex<PoState>>, dt_us: u64) {
    let dt = dt_us.min(100_000);
    let in_main = ctx.scene_kind() == Some(SceneKindV1::InGame)
        && ctx.client_scene_kind() == Some(ClientSceneKindV1::Main);
    if !in_main {
        if st.lock().unwrap().gala.active {
            gala_close(ctx, st);
        }
        if ctx.ui_exists(GALA_INV_PATH) {
            let _ = ctx.ui_set_visible(GALA_INV_PATH, false);
        }
        return;
    }

    let active = st.lock().unwrap().gala.active;
    if !active {
        // 非盛典播放态：每 30 帧检查一次是否有新盛典待看（绝不干扰综合赛制打开态）
        let (check_now, panel_open) = {
            let s = st.lock().unwrap();
            (s.frames % 30 == 0, s.open)
        };
        if panel_open {
            if ctx.ui_exists(GALA_INV_PATH) && ctx.ui_visible(GALA_INV_PATH) == Some(true) {
                let _ = ctx.ui_set_visible(GALA_INV_PATH, false);
            }
            return;
        }
        if !check_now && st.lock().unwrap().gala.inv_shown_id.is_empty() {
            return;
        }
        let pending = ctx.save_get_string(GALA_PENDING_KEY).unwrap_or_default();
        let dismissed = st.lock().unwrap().gala.inv_dismissed.contains(&pending);
        if pending.is_empty() || dismissed {
            if ctx.ui_exists(GALA_INV_PATH) && ctx.ui_visible(GALA_INV_PATH) == Some(true) {
                let _ = ctx.ui_set_visible(GALA_INV_PATH, false);
            }
            st.lock().unwrap().gala.inv_shown_id.clear();
            return;
        }
        gala_ensure_invite(ctx, st);
        if ctx.ui_exists(GALA_INV_PATH) {
            let need_text = st.lock().unwrap().gala.inv_shown_id != pending;
            if need_text {
                let evs = po_read_honor_events(ctx);
                let title = evs
                    .iter()
                    .find(|e| e.id == pending)
                    .map(|e| e.title.clone())
                    .unwrap_or_else(|| "KPL 颁奖盛典".into());
                let _ = ctx.ui_set_text(
                    &format!("{GALA_INV_PATH}.desc"),
                    &format!("{} 颁奖盛典已就绪，诚邀您出席！", title),
                );
                st.lock().unwrap().gala.inv_shown_id = pending;
            }
            if ctx.ui_visible(GALA_INV_PATH) != Some(true) {
                let _ = ctx.ui_set_visible(GALA_INV_PATH, true);
            }
        }
        return;
    }

    // ---- 盛典全屏播放态 ----
    if ctx.key_pressed("Escape") {
        gala_close(ctx, st);
        return;
    }
    if ctx.key_pressed("Space") || ctx.key_pressed("Return") || ctx.key_pressed("Right") {
        gala_advance(ctx, st);
        if !st.lock().unwrap().gala.active {
            return;
        }
    }

    gala_ensure_ui(ctx, st);
    if !ctx.ui_exists(GALA_ROOT_PATH) {
        return;
    }
    if ctx.ui_visible(GALA_ROOT_PATH) != Some(true) {
        let _ = ctx.ui_set_visible(GALA_ROOT_PATH, true);
    }

    // 推进计时器、打字机字符与自动播下一幕
    let (slide_idx, slide_count, slide_opt, ev_title, auto_play, need_render, play_sfx, play_fw2, play_type, typed_now, curtain_u, auto_advance) = {
        let mut s = st.lock().unwrap();
        s.gala.slide_elapsed_us = s.gala.slide_elapsed_us.saturating_add(dt);
        s.gala.total_elapsed_us = s.gala.total_elapsed_us.saturating_add(dt);
        let idx = s.gala.slide_idx;
        let cnt = s.gala.slides.len();
        let sl = s.gala.slides.get(idx).cloned();
        let mut play_sfx = GalaSfxKind::None;
        let mut play_fw2 = false;
        let mut play_type = false;
        let mut auto_adv = false;

        if let Some(ref cur) = sl {
            if s.gala.last_sfx_slide != idx {
                s.gala.last_sfx_slide = idx;
                play_sfx = cur.sfx.clone();
            }
            if cur.is_finale && !s.gala.firework2_played && s.gala.slide_elapsed_us >= 1_450_000 {
                s.gala.firework2_played = true;
                play_fw2 = true;
            }
            let total_ch = cur.speech.chars().count();
            let target_ch = ((s.gala.slide_elapsed_us / 28_000) as usize).min(total_ch);
            if target_ch > s.gala.typed_chars {
                if target_ch % 3 == 0 && target_ch < total_ch {
                    play_type = true;
                }
                s.gala.typed_chars = target_ch;
            }
            let type_done_us = (total_ch as u64) * 28_000;
            if s.gala.auto_play
                && s.gala.typed_chars >= total_ch
                && s.gala.slide_elapsed_us >= type_done_us + cur.auto_hold_ms * 1000
            {
                auto_adv = true;
            }
        }
        let need_r = s.gala.rendered_slide != idx;
        let cu = (s.gala.total_elapsed_us as f32 / 1_350_000.0).clamp(0.0, 1.0);
        (
            idx,
            cnt,
            sl,
            s.gala.event_title.clone(),
            s.gala.auto_play,
            need_r,
            play_sfx,
            play_fw2,
            play_type,
            s.gala.typed_chars,
            cu,
            auto_adv,
        )
    };

    match play_sfx {
        GalaSfxKind::Applause => {
            let _ = ctx.play_sound("asset/base/sound/sfx/Applause", 0.72);
        }
        GalaSfxKind::Cheer => {
            let _ = ctx.play_sound("asset/base/sound/sfx/Crowd Cheer SFX", 0.78);
        }
        GalaSfxKind::FinaleFirework => {
            let _ = ctx.play_sound("asset/base/sound/sfx/Crowd Cheer SFX", 0.85);
            let _ = ctx.play_sound("asset/base/sound/sfx/celebration_firework", 0.85);
        }
        GalaSfxKind::None => {}
    }
    if play_fw2 {
        let _ = ctx.play_sound("asset/base/sound/sfx/celebration_firework", 0.80);
    }
    if play_type {
        let _ = ctx.play_sound("asset/base/sound/sfx/text_typing", 0.35);
    }

    // 开幕左右大幕平滑向两侧拉开（三次缓出）
    let curtain_done = st.lock().unwrap().gala.curtain_done;
    if !curtain_done {
        let ease = 1.0 - (1.0 - curtain_u).powi(3);
        let lx = -(ease * 980.0) as i32;
        let rx = 960 + (ease * 980.0) as i32;
        let _ = ctx.ui_set_properties(&format!("{GALA_ROOT_PATH}.curtain_l"), &format!("x: {lx}px;"));
        let _ = ctx.ui_set_properties(&format!("{GALA_ROOT_PATH}.curtain_r"), &format!("x: {rx}px;"));
        if curtain_u >= 1.0 {
            let _ = ctx.ui_set_visible(&format!("{GALA_ROOT_PATH}.curtain_l"), false);
            let _ = ctx.ui_set_visible(&format!("{GALA_ROOT_PATH}.curtain_r"), false);
            st.lock().unwrap().gala.curtain_done = true;
        } else {
            let _ = ctx.ui_set_visible(&format!("{GALA_ROOT_PATH}.curtain_l"), true);
            let _ = ctx.ui_set_visible(&format!("{GALA_ROOT_PATH}.curtain_r"), true);
        }
    }

    // 切幕时一次性填充舞台卡片与图片
    let Some(sl) = slide_opt else {
        gala_close(ctx, st);
        return;
    };
    if need_render {
        st.lock().unwrap().gala.rendered_slide = slide_idx;
        let _ = ctx.ui_set_text(&format!("{GALA_ROOT_PATH}.topbar.ev_name"), &format!("{} · 颁奖盛典", ev_title));
        let _ = ctx.ui_set_text(
            &format!("{GALA_ROOT_PATH}.topbar.progress"),
            &format!("第 {} / {} 幕", slide_idx + 1, slide_count),
        );
        let is_grid = !sl.grid.is_empty();
        let _ = ctx.ui_set_visible(&format!("{GALA_ROOT_PATH}.hero_card"), !is_grid);
        let _ = ctx.ui_set_visible(&format!("{GALA_ROOT_PATH}.grid5"), is_grid);
        if !is_grid {
            let hc = format!("{GALA_ROOT_PATH}.hero_card");
            let _ = ctx.ui_set_text(&format!("{hc}.act_badge.txt"), &sl.act_tag);
            let _ = ctx.ui_set_text(&format!("{hc}.main_title"), &sl.title);
            let _ = ctx.ui_set_text(&format!("{hc}.sub_title"), &sl.subtitle);
            let _ = ctx.ui_set_text(&format!("{hc}.detail"), &sl.detail);
            let _ = ctx.ui_set_text(&format!("{hc}.champ_cap"), &sl.champ_caption);
            let logo_ok = sl.logo_tid != usize::MAX
                && ctx
                    .record_get_string(RecordKindV1::Team, sl.logo_tid, "logo")
                    .map(|l| !l.is_empty() && ctx.ui_set_team_logo(&format!("{hc}.logo_slot.logo"), &l))
                    .unwrap_or(false);
            let _ = ctx.ui_set_visible(&format!("{hc}.logo_slot"), logo_ok);
            let ch_ok = !sl.champ.is_empty()
                && ctx.ui_set_champion_icon(&format!("{hc}.champ_slot.cicon"), &sl.champ, 112.0, 112.0, 2.0);
            let _ = ctx.ui_set_visible(&format!("{hc}.champ_slot"), ch_ok);
            let _ = ctx.ui_set_visible(&format!("{hc}.champ_cap"), ch_ok);
        } else {
            let g5 = format!("{GALA_ROOT_PATH}.grid5");
            let _ = ctx.ui_set_text(&format!("{g5}.gtitle"), &sl.title);
            let _ = ctx.ui_set_text(&format!("{g5}.gsub"), &sl.subtitle);
            for lane in 0..5 {
                let card = format!("{g5}.g{lane}");
                if let Some(it) = sl.grid.iter().find(|x| x.lane == lane) {
                    let _ = ctx.ui_set_visible(&card, true);
                    let _ = ctx.ui_set_text(&format!("{card}.hdr"), &it.header);
                    let _ = ctx.ui_set_text(&format!("{card}.bdg"), &it.badge);
                    let _ = ctx.ui_set_text(&format!("{card}.nm"), &it.name);
                    let _ = ctx.ui_set_text(&format!("{card}.tm"), &it.team_name);
                    let _ = ctx.ui_set_text(&format!("{card}.st"), &it.stat);
                    let l_ok = it.tid != usize::MAX
                        && ctx
                            .record_get_string(RecordKindV1::Team, it.tid, "logo")
                            .map(|l| !l.is_empty() && ctx.ui_set_team_logo(&format!("{card}.lslot.logo"), &l))
                            .unwrap_or(false);
                    let _ = ctx.ui_set_visible(&format!("{card}.lslot.logo"), l_ok);
                    let c_ok = !it.champ.is_empty()
                        && ctx.ui_set_champion_icon(&format!("{card}.cslot.cicon"), &it.champ, 76.0, 76.0, 2.0);
                    let _ = ctx.ui_set_visible(&format!("{card}.cslot"), c_ok);
                    let lx = if c_ok { 34 } else { 96 };
                    let _ = ctx.ui_set_properties(&format!("{card}.lslot"), &format!("x: {lx}px;"));
                } else {
                    let _ = ctx.ui_set_visible(&card, false);
                }
            }
        }
    }

    // 顶栏自动播放按钮文字 + 主持人打字机字幕按变化增量更新（避免 60 FPS 无谓文本重排）
    let (need_auto_upd, need_type_upd) = {
        let mut s = st.lock().unwrap();
        let au = need_render || s.gala.last_auto_rendered != Some(auto_play);
        if au {
            s.gala.last_auto_rendered = Some(auto_play);
        }
        let tu = need_render || s.gala.last_typed_rendered != typed_now;
        if tu {
            s.gala.last_typed_rendered = typed_now;
        }
        (au, tu)
    };
    if need_auto_upd {
        let _ = ctx.ui_set_text(
            &format!("{GALA_ROOT_PATH}.auto_btn"),
            if auto_play { "自动播放：开" } else { "自动播放：关" },
        );
    }
    if need_type_upd {
        let shown: String = sl.speech.chars().take(typed_now).collect();
        let _ = ctx.ui_set_text(&format!("{GALA_ROOT_PATH}.log.contents.text"), &shown);
        let done_typing = typed_now >= sl.speech.chars().count();
        let next_hint = if slide_idx + 1 >= slide_count {
            "点击屏幕 / 空格键 结束盛典 ▾"
        } else {
            "点击屏幕 / 空格键 下一幕 ▾"
        };
        let _ = ctx.ui_set_text(&format!("{GALA_ROOT_PATH}.log.contents.hint"), next_hint);
        let _ = ctx.ui_set_visible(&format!("{GALA_ROOT_PATH}.log.contents.hint"), done_typing);
    }

    if auto_advance {
        gala_advance(ctx, st);
    }
}

/// `post_render` 实时光效粒子层（仅在盛典播放时绘制，关闭时 0 开销）：
/// - 双侧扫射金色聚光灯束
/// - 揭晓瞬间金光脉冲环 + 卡片顶部流光扫掠
/// - 压轴幕（总冠军 & FMVP / 年度最佳选手）满屏金青飘带彩纸雨 + 三重礼花烟花绽放！
pub(crate) fn gala_post_render(ctx: &mut StableClient<'_>, st: &Arc<Mutex<PoState>>) {
    let (active, t_us, s_us, is_opening, is_finale, is_grid) = {
        let s = st.lock().unwrap();
        if !s.gala.active {
            return;
        }
        let sl = s.gala.slides.get(s.gala.slide_idx);
        (
            true,
            s.gala.total_elapsed_us,
            s.gala.slide_elapsed_us,
            sl.map_or(false, |x| x.is_opening),
            sl.map_or(false, |x| x.is_finale),
            sl.map_or(false, |x| !x.grid.is_empty()),
        )
    };
    if !active || !ctx.can_draw() {
        return;
    }
    let map = if ctx.draw_map_size("UI").is_some() {
        "UI"
    } else {
        "Default"
    };
    let (sw, sh) = ctx.draw_map_size(map).unwrap_or((1920.0, 1080.0));
    let t = t_us as f32 / 1_000_000.0;
    let st_sec = s_us as f32 / 1_000_000.0;
    let z = 2520;

    // 1) 舞台顶部双侧扫射聚光灯束（柔和金光 + 青光交错摇摆）
    let lx1 = sw * 0.12;
    let lx2 = sw * 0.88;
    let tx1 = sw * (0.45 + 0.24 * (t * 0.85).sin());
    let tx2 = sw * (0.55 - 0.24 * (t * 0.72 + 1.2).sin());
    let _ = ctx.draw_line(map, lx1, 64.0, tx1, sh * 0.72, 92.0, z, pack_rgba(0xffd76a, 0.055));
    let _ = ctx.draw_line(map, lx1, 64.0, tx1, sh * 0.72, 34.0, z + 1, pack_rgba(0xffeaa0, 0.08));
    let _ = ctx.draw_line(map, lx2, 64.0, tx2, sh * 0.72, 92.0, z, pack_rgba(0x37d5b3, 0.045));
    let _ = ctx.draw_line(map, lx2, 64.0, tx2, sh * 0.72, 34.0, z + 1, pack_rgba(0x99f6e4, 0.065));

    // 2) 每幕揭晓瞬间（非开幕拉幕阶段前 0.95s）：中央金光扩散光环 + 卡顶金色流光扫掠
    if !is_opening && st_sec < 0.95 {
        let u = (st_sec / 0.95).clamp(0.0, 1.0);
        let alpha = (1.0 - u) * 0.42;
        let r = 80.0 + u * 340.0;
        let _ = ctx.draw_circle(map, sw * 0.5, 340.0, r, z + 2, pack_rgba(0xffd76a, alpha * 0.35));
        let sweep_w = if is_grid { 1500.0 } else { 1100.0 };
        let sx0 = (sw - sweep_w) * 0.5;
        let sy = if is_grid { 216.0 } else { 148.0 };
        let bar_x = sx0 + u * (sweep_w - 180.0);
        let _ = ctx.draw_rect(
            map,
            bar_x,
            sy,
            180.0,
            5.0,
            z + 4,
            2.5,
            pack_rgba(0xfff3c4, (1.0 - u * 0.5) * 0.95),
        );
    }

    // 3) 压轴大赏幕（总冠军 & FMVP / 年度最佳选手）：金色彩带雨 + 三重礼花烟花绽放！
    if is_finale {
        // 48 条零分配确定性飘落彩带粒子（金 / 浅金 / 翡翠青 / 纯白）
        let palette = [0xffd76a, 0xffe58f, 0x37d5b3, 0xf8fafc, 0xf59e0b];
        for i in 0..48usize {
            let fi = i as f32;
            let seed_x = ((i * 197 + 53) % 1000) as f32 / 1000.0;
            let speed = 135.0 + ((i * 73) % 140) as f32;
            let phase = ((i * 311) % 1000) as f32 / 1000.0;
            let y = ((st_sec * speed + phase * sh) % (sh + 40.0)) - 20.0;
            let sway = (t * 2.4 + fi * 0.7).sin() * 24.0;
            let x = seed_x * sw + sway;
            let w = 7.0 + (i % 4) as f32 * 2.5;
            let h = 11.0 + ((i * 3) % 5) as f32 * 2.0;
            let col = palette[i % palette.len()];
            let a = 0.78 * (1.0 - (y / sh).clamp(0.0, 1.0) * 0.25);
            let _ = ctx.draw_rect(map, x, y, w, h, z + 5, 2.0, pack_rgba(col, a));
        }

        // 三组周期礼花烟花（左、右、中上）
        let bursts = [
            (sw * 0.20, 220.0, 0.0f32, 0xffd76a),
            (sw * 0.80, 200.0, 0.65f32, 0x37d5b3),
            (sw * 0.50, 140.0, 1.35f32, 0xffe58f),
        ];
        for (bx, by, delay, rgb) in bursts {
            if st_sec < delay {
                continue;
            }
            let local = (st_sec - delay) % 2.4;
            if local > 1.35 {
                continue;
            }
            let u = local / 1.35;
            let ease = 1.0 - (1.0 - u).powi(2);
            let fade = (1.0 - u).powi(2);
            for ray in 0..16usize {
                let ang = (ray as f32) * (std::f32::consts::TAU / 16.0);
                let dist = ease * 155.0;
                let px = bx + ang.cos() * dist;
                let py = by + ang.sin() * dist + u * u * 36.0;
                let pr = (5.2 - u * 3.0).max(1.5);
                let _ = ctx.draw_circle(map, px, py, pr, z + 6, pack_rgba(rgb, fade * 0.95));
                let tx = bx + ang.cos() * (dist * 0.78);
                let ty = by + ang.sin() * (dist * 0.78) + u * u * 24.0;
                let _ = ctx.draw_line(map, tx, ty, px, py, 2.2, z + 5, pack_rgba(0xfff7cc, fade * 0.55));
            }
        }
    }
}
