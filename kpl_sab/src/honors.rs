use crate::*;

// ============================ KPL 荣誉体系与全 18 队数据合流（v2.3.0） ============================
//
// 职责：
// 1. 屏蔽 TACC2(A) / TACJ(B) 假最佳阵容评选，并保护 TACC(S) 在三组 3×45 场收官合流前不抢跑；
// 2. 常规赛收官时将 S + A + B 三组（含 4 场 BO7 卡位赛，剔除 12 支挂名队）的 18 队选手统计
//    无损合并写回 `S.statistics`，让原生颁奖典礼/生涯履历/名人堂全部切为全 18 队真实口径；
// 3. 按三轮分组含金量（S ×1.15 / A ×1.00 / B ×0.85，第 1 轮均等 ×1.00）评选：
//      - KPL 最佳一阵 / 二阵 / 三阵（15 人，写回 `S.all_pro` + 去重同步 `Athlete.career_awards`）
//      - KPL 五大分路王（对抗路 / 打野 / 中路 / 发育路 / 游走，结合分路专属指标 + 招牌英雄）
//      - KPL 常规赛 MVP（含 Top 3 候选人得分）
// 4. 季后赛 15 场收官后通扫全部 `MatchReplay` 评选：
//      - KPL 季后赛 MVP（补齐原生漏算的败者组 7 场，去重同步 `career_awards`）
//      - 总决赛 FMVP + 招牌英雄（图标直出）
//      - 赛季最佳新秀 / 最佳突破战队（黑马奖）/ 最佳主教练（含玩家执教高亮）
// 5. 国际赛（世挑杯 / 年总）记录冠军、比分与 FMVP（含招牌英雄）；年总结束后自动触发
//    「KPL 年度荣耀盛典」（年度最佳选手 / 年度最佳阵容 / 年度最佳俱乐部 / 年度最佳新秀）；
// 6. 旧档升级自动扫描历史完赛容器与 `MatchReplay` 回填荣誉墙；通过 `kpl_honor_board` 与
//    `kpl_gala_pending` 供客户端「荣誉殿堂」第 5 页签与「KPL 颁奖盛典」全屏交互动画消费。

/// 客户端「荣誉殿堂」与「KPL 颁奖盛典」共用的存档落盘键。
pub(crate) const HONOR_BOARD_KEY: &str = "kpl_honor_board";
/// 历届荣誉归档列表（按事件键索引：`split:{year}:{Split}:{tag}` / `cup:{year}:{Masters|Champions}:{cid}` / `annual:{year}`）。
pub(crate) const HONOR_INDEX_KEY: &str = "kpl_honor_index";
pub(crate) const HONOR_EVENT_PREFIX: &str = "kpl_honor_ev_";
/// 最新待观看的 KPL 颁奖盛典事件 id（客户端回主界面时弹邀请函，看完/略过发 `kpl.gala.seen` 消掉）。
pub(crate) const GALA_PENDING_KEY: &str = "kpl_gala_pending";
pub(crate) const GALA_SEEN_KEY: &str = "kpl_gala_seen";
/// 历史已达标出场的老将 athlete id 集合（用于新秀判定：首次达标或 age <= 19）。
pub(crate) const VETERAN_AIDS_KEY: &str = "kpl_veteran_aids";
/// 常规赛最佳阵容/分路王/MVP 最低出场小局数门槛（若短赛程/单测整体不足则自动降级到 6）。
pub(crate) const REG_MIN_MATCHES: i64 = 18;
/// 占位空最佳阵容 JSON（防引擎在 A/B 组或未合流的 S 组触发假评选）。
pub(crate) const ALL_PRO_SENTINEL: &str = "{\"date\":\"2099-12-31\",\"entries\":[]}";

pub(crate) const LANE_NAMES_CN: [&str; 5] = ["对抗路", "打野", "中路", "发育路", "游走"];
pub(crate) const LANE_ENUM_JSON: [&str; 5] = ["Top", "Jungle", "Mid", "Bottom", "Support"];
pub(crate) const LANE_KING_TITLES: [&str; 5] = [
    "最强对抗路",
    "最强打野",
    "最强中路",
    "最强发育路",
    "最强游走",
];

// ============================ 零依赖无损 JSON AST ============================

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum JVal {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Arr(Vec<JVal>),
    Obj(Vec<(String, JVal)>),
}

impl JVal {
    pub(crate) fn as_obj(&self) -> Option<&[(String, JVal)]> {
        match self {
            JVal::Obj(v) => Some(v),
            _ => None,
        }
    }

    pub(crate) fn as_arr(&self) -> Option<&[JVal]> {
        match self {
            JVal::Arr(v) => Some(v),
            _ => None,
        }
    }

    pub(crate) fn get(&self, key: &str) -> Option<&JVal> {
        self.as_obj()?
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
    }

    pub(crate) fn as_i64(&self) -> Option<i64> {
        match self {
            JVal::Int(n) => Some(*n),
            JVal::Float(f) if f.is_finite() => Some(f.round() as i64),
            _ => None,
        }
    }

    pub(crate) fn as_f64(&self) -> Option<f64> {
        match self {
            JVal::Int(n) => Some(*n as f64),
            JVal::Float(f) if f.is_finite() => Some(*f),
            _ => None,
        }
    }

    pub(crate) fn as_str(&self) -> Option<&str> {
        match self {
            JVal::Str(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub(crate) fn as_bool(&self) -> Option<bool> {
        match self {
            JVal::Bool(b) => Some(*b),
            _ => None,
        }
    }
}

struct JParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JParser<'a> {
    fn new(s: &'a str) -> Self {
        Self {
            bytes: s.as_bytes(),
            pos: 0,
        }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() {
            match self.bytes[self.pos] {
                b' ' | b'\t' | b'\r' | b'\n' => self.pos += 1,
                _ => break,
            }
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip_ws();
        self.bytes.get(self.pos).copied()
    }

    fn parse_val(&mut self, depth: usize) -> Option<JVal> {
        if depth > 48 {
            return None;
        }
        match self.peek()? {
            b'{' => self.parse_obj(depth + 1),
            b'[' => self.parse_arr(depth + 1),
            b'"' => self.parse_str().map(JVal::Str),
            b't' => self.eat_lit(b"true").then_some(JVal::Bool(true)),
            b'f' => self.eat_lit(b"false").then_some(JVal::Bool(false)),
            b'n' => self.eat_lit(b"null").then_some(JVal::Null),
            b'-' | b'0'..=b'9' => self.parse_num(),
            _ => None,
        }
    }

    fn eat_lit(&mut self, lit: &[u8]) -> bool {
        if self.bytes.get(self.pos..self.pos + lit.len()) == Some(lit) {
            self.pos += lit.len();
            true
        } else {
            false
        }
    }

    fn parse_str(&mut self) -> Option<String> {
        self.skip_ws();
        if self.bytes.get(self.pos) != Some(&b'"') {
            return None;
        }
        self.pos += 1;
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b == b'"' {
                self.pos += 1;
                return Some(out);
            }
            if b == b'\\' {
                self.pos += 1;
                let esc = *self.bytes.get(self.pos)?;
                self.pos += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000C}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let hex = std::str::from_utf8(self.bytes.get(self.pos..self.pos + 4)?).ok()?;
                        let code = u16::from_str_radix(hex, 16).ok()?;
                        self.pos += 4;
                        if (0xD800..=0xDBFF).contains(&code)
                            && self.bytes.get(self.pos..self.pos + 2) == Some(b"\\u")
                        {
                            self.pos += 2;
                            let hex2 = std::str::from_utf8(self.bytes.get(self.pos..self.pos + 4)?).ok()?;
                            let low = u16::from_str_radix(hex2, 16).ok()?;
                            self.pos += 4;
                            let cp = 0x10000
                                + (((code as u32 - 0xD800) << 10) | (low as u32 - 0xDC00));
                            if let Some(ch) = char::from_u32(cp) {
                                out.push(ch);
                            }
                        } else if let Some(ch) = char::from_u32(code as u32) {
                            out.push(ch);
                        }
                    }
                    other => out.push(other as char),
                }
            } else {
                let start = self.pos;
                while self.pos < self.bytes.len()
                    && self.bytes[self.pos] != b'"'
                    && self.bytes[self.pos] != b'\\'
                {
                    self.pos += 1;
                }
                let seg = std::str::from_utf8(&self.bytes[start..self.pos]).ok()?;
                out.push_str(seg);
            }
        }
        None
    }

    fn parse_num(&mut self) -> Option<JVal> {
        self.skip_ws();
        let start = self.pos;
        if self.bytes.get(self.pos) == Some(&b'-') {
            self.pos += 1;
        }
        let mut is_float = false;
        while self.pos < self.bytes.len() {
            match self.bytes[self.pos] {
                b'0'..=b'9' => self.pos += 1,
                b'.' | b'e' | b'E' | b'+' | b'-' if self.pos > start => {
                    if matches!(self.bytes[self.pos], b'.' | b'e' | b'E') {
                        is_float = true;
                    }
                    self.pos += 1;
                }
                _ => break,
            }
        }
        let raw = std::str::from_utf8(&self.bytes[start..self.pos]).ok()?;
        if !is_float {
            if let Ok(n) = raw.parse::<i64>() {
                return Some(JVal::Int(n));
            }
        }
        raw.parse::<f64>().ok().map(JVal::Float)
    }

    fn parse_arr(&mut self, depth: usize) -> Option<JVal> {
        self.pos += 1; // '['
        let mut out = Vec::new();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Some(JVal::Arr(out));
        }
        loop {
            out.push(self.parse_val(depth)?);
            match self.peek()? {
                b',' => self.pos += 1,
                b']' => {
                    self.pos += 1;
                    return Some(JVal::Arr(out));
                }
                _ => return None,
            }
        }
    }

    fn parse_obj(&mut self, depth: usize) -> Option<JVal> {
        self.pos += 1; // '{'
        let mut out = Vec::new();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Some(JVal::Obj(out));
        }
        loop {
            let k = self.parse_str()?;
            if self.peek() != Some(b':') {
                return None;
            }
            self.pos += 1;
            let v = self.parse_val(depth)?;
            out.push((k, v));
            match self.peek()? {
                b',' => self.pos += 1,
                b'}' => {
                    self.pos += 1;
                    return Some(JVal::Obj(out));
                }
                _ => return None,
            }
        }
    }
}

pub(crate) fn jval_parse(s: &str) -> Option<JVal> {
    let mut p = JParser::new(s);
    let v = p.parse_val(0)?;
    p.skip_ws();
    (p.pos == p.bytes.len()).then_some(v)
}

pub(crate) fn jval_escape_str(s: &str, out: &mut String) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

pub(crate) fn jval_write(v: &JVal, out: &mut String) {
    match v {
        JVal::Null => out.push_str("null"),
        JVal::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        JVal::Int(n) => out.push_str(&n.to_string()),
        JVal::Float(f) => {
            if f.is_finite() {
                if f.fract() == 0.0 {
                    out.push_str(&format!("{:.1}", f));
                } else {
                    out.push_str(&format!("{}", f));
                }
            } else {
                out.push_str("0.0");
            }
        }
        JVal::Str(s) => jval_escape_str(s, out),
        JVal::Arr(arr) => {
            out.push('[');
            for (i, item) in arr.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                jval_write(item, out);
            }
            out.push(']');
        }
        JVal::Obj(kvs) => {
            out.push('{');
            for (i, (k, val)) in kvs.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                jval_escape_str(k, out);
                out.push(':');
                jval_write(val, out);
            }
            out.push('}');
        }
    }
}

pub(crate) fn jval_to_string(v: &JVal) -> String {
    let mut out = String::new();
    jval_write(v, &mut out);
    out
}

pub(crate) fn tsv_clean(s: &str) -> String {
    s.replace(['\t', '\n', '\r'], " ").trim().to_string()
}

// ============================ AthleteStatistics 16 字段无损模型 ============================

#[derive(Clone, Debug, Default)]
pub(crate) struct ChampDet {
    pub(crate) matches: i64,
    pub(crate) wins: i64,
    pub(crate) rating: f64,
    pub(crate) dealing: f64,
    pub(crate) tanking: f64,
    pub(crate) healing: f64,
}

impl ChampDet {
    fn from_jval(v: &JVal) -> Self {
        Self {
            matches: v.get("matches").and_then(JVal::as_i64).unwrap_or(0),
            wins: v.get("wins").and_then(JVal::as_i64).unwrap_or(0),
            rating: v.get("rating").and_then(JVal::as_f64).unwrap_or(0.0),
            dealing: v.get("dealing").and_then(JVal::as_f64).unwrap_or(0.0),
            tanking: v.get("tanking").and_then(JVal::as_f64).unwrap_or(0.0),
            healing: v.get("healing").and_then(JVal::as_f64).unwrap_or(0.0),
        }
    }

    fn add_from(&mut self, other: &Self) {
        self.matches += other.matches;
        self.wins += other.wins;
        self.rating += other.rating;
        self.dealing += other.dealing;
        self.tanking += other.tanking;
        self.healing += other.healing;
    }

    fn to_jval(&self, float_stats: bool) -> JVal {
        let num = |f: f64| {
            if float_stats {
                JVal::Float(f)
            } else {
                JVal::Int(f.round() as i64)
            }
        };
        JVal::Obj(vec![
            ("matches".into(), JVal::Int(self.matches)),
            ("wins".into(), JVal::Int(self.wins)),
            ("rating".into(), JVal::Float(self.rating)),
            ("dealing".into(), num(self.dealing)),
            ("tanking".into(), num(self.tanking)),
            ("healing".into(), num(self.healing)),
        ])
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct AthStat {
    pub(crate) matches: i64,
    pub(crate) wins: i64,
    pub(crate) mvp: i64,
    pub(crate) kills: i64,
    pub(crate) deaths: i64,
    pub(crate) assists: i64,
    pub(crate) solo_kill: i64,
    pub(crate) solo_killed: i64,
    pub(crate) rating: f64,
    pub(crate) dealing: f64,
    pub(crate) tanking: f64,
    pub(crate) healing: f64,
    pub(crate) gold: f64,
    pub(crate) level: f64,
    pub(crate) played_champion: HashMap<String, i64>,
    pub(crate) champion_detail: HashMap<String, ChampDet>,
    /// 记录原始 JSON 中 dealing/gold/level 是否为浮点，写回时保留原标量类型防 serde 拒绝。
    pub(crate) dealing_is_float: bool,
    pub(crate) gold_is_float: bool,
    pub(crate) level_is_float: bool,
}

impl AthStat {
    pub(crate) fn looks_like_stat_obj(v: &JVal) -> bool {
        v.get("matches").is_some() && (v.get("kills").is_some() || v.get("rating").is_some())
    }

    pub(crate) fn from_jval(v: &JVal) -> Self {
        let mut played_champion = HashMap::new();
        if let Some(kvs) = v.get("played_champion").and_then(JVal::as_obj) {
            for (k, val) in kvs {
                if let Some(n) = val.as_i64() {
                    played_champion.insert(k.clone(), n);
                }
            }
        }
        let mut champion_detail = HashMap::new();
        if let Some(kvs) = v.get("champion_detail").and_then(JVal::as_obj) {
            for (k, val) in kvs {
                champion_detail.insert(k.clone(), ChampDet::from_jval(val));
            }
        }
        let is_flt = |key: &str| matches!(v.get(key), Some(JVal::Float(_)));
        Self {
            matches: v.get("matches").and_then(JVal::as_i64).unwrap_or(0),
            wins: v.get("wins").and_then(JVal::as_i64).unwrap_or(0),
            mvp: v.get("mvp").and_then(JVal::as_i64).unwrap_or(0),
            kills: v.get("kills").and_then(JVal::as_i64).unwrap_or(0),
            deaths: v.get("deaths").and_then(JVal::as_i64).unwrap_or(0),
            assists: v.get("assists").and_then(JVal::as_i64).unwrap_or(0),
            solo_kill: v.get("solo_kill").and_then(JVal::as_i64).unwrap_or(0),
            solo_killed: v.get("solo_killed").and_then(JVal::as_i64).unwrap_or(0),
            rating: v.get("rating").and_then(JVal::as_f64).unwrap_or(0.0),
            dealing: v.get("dealing").and_then(JVal::as_f64).unwrap_or(0.0),
            tanking: v.get("tanking").and_then(JVal::as_f64).unwrap_or(0.0),
            healing: v.get("healing").and_then(JVal::as_f64).unwrap_or(0.0),
            gold: v.get("gold").and_then(JVal::as_f64).unwrap_or(0.0),
            level: v.get("level").and_then(JVal::as_f64).unwrap_or(0.0),
            played_champion,
            champion_detail,
            dealing_is_float: is_flt("dealing"),
            gold_is_float: is_flt("gold"),
            level_is_float: is_flt("level"),
        }
    }

    pub(crate) fn add_from(&mut self, other: &Self) {
        self.matches += other.matches;
        self.wins += other.wins;
        self.mvp += other.mvp;
        self.kills += other.kills;
        self.deaths += other.deaths;
        self.assists += other.assists;
        self.solo_kill += other.solo_kill;
        self.solo_killed += other.solo_killed;
        self.rating += other.rating;
        self.dealing += other.dealing;
        self.tanking += other.tanking;
        self.healing += other.healing;
        self.gold += other.gold;
        self.level += other.level;
        self.dealing_is_float |= other.dealing_is_float;
        self.gold_is_float |= other.gold_is_float;
        self.level_is_float |= other.level_is_float;
        for (k, &v) in &other.played_champion {
            *self.played_champion.entry(k.clone()).or_insert(0) += v;
        }
        for (k, det) in &other.champion_detail {
            self.champion_detail
                .entry(k.clone())
                .or_default()
                .add_from(det);
        }
    }

    pub(crate) fn to_jval(&self) -> JVal {
        let mut pc: Vec<(String, JVal)> = self
            .played_champion
            .iter()
            .map(|(k, &v)| (k.clone(), JVal::Int(v)))
            .collect();
        pc.sort_by(|a, b| a.0.cmp(&b.0));
        let mut cd: Vec<(String, JVal)> = self
            .champion_detail
            .iter()
            .map(|(k, d)| (k.clone(), d.to_jval(self.dealing_is_float)))
            .collect();
        cd.sort_by(|a, b| a.0.cmp(&b.0));
        let num = |f: f64, is_f: bool| {
            if is_f {
                JVal::Float(f)
            } else {
                JVal::Int(f.round() as i64)
            }
        };
        JVal::Obj(vec![
            ("matches".into(), JVal::Int(self.matches)),
            ("wins".into(), JVal::Int(self.wins)),
            ("mvp".into(), JVal::Int(self.mvp)),
            ("kills".into(), JVal::Int(self.kills)),
            ("deaths".into(), JVal::Int(self.deaths)),
            ("assists".into(), JVal::Int(self.assists)),
            ("solo_kill".into(), JVal::Int(self.solo_kill)),
            ("solo_killed".into(), JVal::Int(self.solo_killed)),
            ("rating".into(), JVal::Float(self.rating)),
            ("dealing".into(), num(self.dealing, self.dealing_is_float)),
            ("tanking".into(), num(self.tanking, self.dealing_is_float)),
            ("healing".into(), num(self.healing, self.dealing_is_float)),
            ("gold".into(), num(self.gold, self.gold_is_float)),
            ("level".into(), num(self.level, self.level_is_float)),
            ("played_champion".into(), JVal::Obj(pc)),
            ("champion_detail".into(), JVal::Obj(cd)),
        ])
    }

    pub(crate) fn avg_rating(&self) -> f64 {
        if self.matches <= 0 {
            return 0.0;
        }
        // 0.8.0 AthleteStatistics.rating 为各小局评分累加值（如 20 局 × 7.5 = 150.0）；
        // 若遇到极少数预平均旧格式（matches >= 4 且 rating <= 10.5）则直接视作均分。
        if self.matches >= 4 && self.rating <= 10.5 {
            self.rating
        } else {
            self.rating / self.matches as f64
        }
    }

    pub(crate) fn win_rate_pct(&self) -> f64 {
        if self.matches <= 0 {
            0.0
        } else {
            (self.wins as f64) * 100.0 / (self.matches as f64)
        }
    }

    pub(crate) fn mvp_rate(&self) -> f64 {
        if self.matches <= 0 {
            0.0
        } else {
            (self.mvp as f64) / (self.matches as f64)
        }
    }

    pub(crate) fn kda(&self) -> f64 {
        ((self.kills + self.assists) as f64) / (self.deaths.max(1) as f64)
    }

    /// 招牌英雄：优先从 `champion_detail` 按「胜场 → 出场数 → 局均评分 → 字典序」取代表英雄，
    /// 退回 `played_champion` 出场最多者。
    pub(crate) fn signature_champion(&self) -> String {
        if !self.champion_detail.is_empty() {
            let mut best: Option<(&String, i64, i64, i64)> = None;
            for (ch, d) in &self.champion_detail {
                if d.matches <= 0 {
                    continue;
                }
                let avg_r = if d.matches >= 4 && d.rating <= 10.5 {
                    (d.rating * 100.0).round() as i64
                } else {
                    (d.rating * 100.0 / d.matches as f64).round() as i64
                };
                // 偏重出场数与胜场（避免 1 场 1 胜压过 8 场 6 胜）
                let score = d.wins * 120 + d.matches * 50;
                let better = match &best {
                    None => true,
                    Some((bc, bs, bw, br)) => {
                        score > *bs
                            || (score == *bs && d.wins > *bw)
                            || (score == *bs && d.wins == *bw && avg_r > *br)
                            || (score == *bs && d.wins == *bw && avg_r == *br && ch < *bc)
                    }
                };
                if better {
                    best = Some((ch, score, d.wins, avg_r));
                }
            }
            if let Some((ch, _, _, _)) = best {
                return ch.clone();
            }
        }
        let mut best_pc: Option<(&String, i64)> = None;
        for (ch, &cnt) in &self.played_champion {
            if cnt <= 0 {
                continue;
            }
            if best_pc.map_or(true, |(bc, bn)| cnt > bn || (cnt == bn && ch < bc)) {
                best_pc = Some((ch, cnt));
            }
        }
        best_pc.map(|(c, _)| c.clone()).unwrap_or_default()
    }
}

/// 探测 `LeagueCompetition.statistics` JSON 的外层结构：
/// - `Flat`：`{"aid": AthleteStatistics}`
/// - `ByTeam`：`{"tid": {"aid": AthleteStatistics}}`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StatsLayout {
    Flat,
    ByTeam,
}

fn detect_stats_layout(vals: &[&JVal]) -> StatsLayout {
    for v in vals {
        let Some(kvs) = v.as_obj() else { continue };
        for (_, child) in kvs {
            if AthStat::looks_like_stat_obj(child) {
                return StatsLayout::Flat;
            }
            if let Some(inner) = child.as_obj() {
                if inner.iter().any(|(_, g)| AthStat::looks_like_stat_obj(g)) {
                    return StatsLayout::ByTeam;
                }
            }
        }
    }
    StatsLayout::Flat
}

/// 纯逻辑：将 S / A / B 三个容器的 `statistics` JSON 无损合并为全 18 队（含 4 场卡位赛、
/// 剔除 12 支挂名队）的统一统计表，并严格保持原容器外层结构（自动兼容 Flat 与 ByTeam）。
///
/// 返回 `(写回 S.statistics 的 JSON, athlete_id -> (team_id_hint, 合并后的 AthStat))`。
pub(crate) fn merge_competition_statistics(
    s_json: &str,
    a_json: &str,
    b_json: &str,
    filler_teams: &HashSet<usize>,
    athlete_team_map: &HashMap<usize, usize>,
) -> Option<(String, HashMap<usize, (usize, AthStat)>)> {
    let vs = jval_parse(s_json).unwrap_or(JVal::Obj(Vec::new()));
    let va = jval_parse(a_json).unwrap_or(JVal::Obj(Vec::new()));
    let vb = jval_parse(b_json).unwrap_or(JVal::Obj(Vec::new()));
    let layout = detect_stats_layout(&[&vs, &va, &vb]);

    let mut merged: HashMap<usize, (usize, AthStat)> = HashMap::new();
    for doc in [&vs, &va, &vb] {
        let Some(kvs) = doc.as_obj() else { continue };
        match layout {
            StatsLayout::Flat => {
                for (k, val) in kvs {
                    let Ok(aid) = k.parse::<usize>() else { continue };
                    if !AthStat::looks_like_stat_obj(val) {
                        continue;
                    }
                    let tid = athlete_team_map.get(&aid).copied().unwrap_or(usize::MAX);
                    if tid != usize::MAX && filler_teams.contains(&tid) {
                        continue;
                    }
                    let st = AthStat::from_jval(val);
                    if st.matches <= 0 {
                        continue;
                    }
                    let e = merged.entry(aid).or_insert_with(|| (tid, AthStat::default()));
                    if e.0 == usize::MAX && tid != usize::MAX {
                        e.0 = tid;
                    }
                    e.1.add_from(&st);
                }
            }
            StatsLayout::ByTeam => {
                for (tk, inner) in kvs {
                    let Ok(doc_tid) = tk.parse::<usize>() else {
                        continue;
                    };
                    if filler_teams.contains(&doc_tid) {
                        continue;
                    }
                    let Some(ath_kvs) = inner.as_obj() else { continue };
                    for (ak, val) in ath_kvs {
                        let Ok(aid) = ak.parse::<usize>() else { continue };
                        if !AthStat::looks_like_stat_obj(val) {
                            continue;
                        }
                        let tid = athlete_team_map.get(&aid).copied().unwrap_or(doc_tid);
                        if filler_teams.contains(&tid) {
                            continue;
                        }
                        let st = AthStat::from_jval(val);
                        if st.matches <= 0 {
                            continue;
                        }
                        let e = merged.entry(aid).or_insert_with(|| (tid, AthStat::default()));
                        e.0 = tid;
                        e.1.add_from(&st);
                    }
                }
            }
        }
    }
    if merged.is_empty() {
        return None;
    }

    let out_jval = match layout {
        StatsLayout::Flat => {
            let mut entries: Vec<(usize, &AthStat)> =
                merged.iter().map(|(&aid, (_, st))| (aid, st)).collect();
            entries.sort_unstable_by_key(|(aid, _)| *aid);
            JVal::Obj(
                entries
                    .into_iter()
                    .map(|(aid, st)| (aid.to_string(), st.to_jval()))
                    .collect(),
            )
        }
        StatsLayout::ByTeam => {
            let mut by_t: HashMap<usize, Vec<(usize, &AthStat)>> = HashMap::new();
            for (&aid, (tid, st)) in &merged {
                if *tid == usize::MAX {
                    continue;
                }
                by_t.entry(*tid).or_default().push((aid, st));
            }
            let mut tids: Vec<usize> = by_t.keys().copied().collect();
            tids.sort_unstable();
            JVal::Obj(
                tids.into_iter()
                    .map(|tid| {
                        let mut list = by_t.remove(&tid).unwrap_or_default();
                        list.sort_unstable_by_key(|(aid, _)| *aid);
                        let inner = JVal::Obj(
                            list.into_iter()
                                .map(|(aid, st)| (aid.to_string(), st.to_jval()))
                                .collect(),
                        );
                        (tid.to_string(), inner)
                    })
                    .collect(),
            )
        }
    };
    Some((jval_to_string(&out_jval), merged))
}

// ============================ 屏蔽 A/B 假最佳阵容 + 保护 S 防抢跑 ============================

/// 检查某个 `LeagueCompetition.all_pro` 是否为空 / null（尚未评选）。
fn all_pro_is_unset(raw: Option<&str>) -> bool {
    match raw.map(str::trim) {
        None | Some("") | Some("null") | Some("None") => true,
        _ => false,
    }
}

/// 在常规赛推进期间（`on_server_start` / `before_management_tick` / `SeasonRollover`）运行，
/// 零 `Athlete` 扫描、带跨 tick 缓存指纹短路：
/// - `TACC2`（A 组）与 `TACJ`（B 组）：写入空占位 `ALL_PRO_SENTINEL`，彻底消灭假最佳阵容、
///   假奖励新闻与假生涯履历；
/// - `TACC`（S 组）：在三组 3×45 场尚未全部完赛且 `stats_merged_{tag}` 尚未落地前同样写入
///   空占位，防引擎在 S 组第 45 场刚结束时用残缺 6 队数据抢跑评出错误最佳阵容。
///   （老存档已 finalize 的历史容器绝不触碰。）
pub(crate) fn guard_kpl_all_pro(ctx: &mut StableServerCtx<'_>) {
    let Some(c) = sab_comps(ctx) else { return };
    let tag = comp_mids(ctx, c.s)
        .and_then(|v| v.first().copied())
        .unwrap_or(0);
    if tag == 0 {
        return;
    }
    let merged = ctx
        .save_get_string(&format!("stats_merged_{}", tag))
        .is_some();
    let sig = (c.s, c.a, c.b, merged);
    if lock_played().all_pro_guarded_sig == Some(sig) {
        return;
    }
    for cid in [c.a, c.b] {
        if is_finalized(ctx, cid) {
            continue;
        }
        let cur = ctx.record_get_json(RecordKindV1::LeagueCompetition, cid, "all_pro");
        if all_pro_is_unset(cur.as_deref()) {
            rec_set_json(
                ctx,
                RecordKindV1::LeagueCompetition,
                cid,
                "all_pro",
                ALL_PRO_SENTINEL,
            );
        }
    }
    if !merged && !is_finalized(ctx, c.s) {
        let cur = ctx.record_get_json(RecordKindV1::LeagueCompetition, c.s, "all_pro");
        if all_pro_is_unset(cur.as_deref()) {
            rec_set_json(
                ctx,
                RecordKindV1::LeagueCompetition,
                c.s,
                "all_pro",
                ALL_PRO_SENTINEL,
            );
        }
    }
    lock_played().all_pro_guarded_sig = Some(sig);
}

// ============================ KPL 分组加权、最佳阵容、五大分路王、常规赛 MVP ============================

#[derive(Clone, Debug)]
pub(crate) struct TeamTierInfo {
    pub(crate) mult: f64,
    pub(crate) r3_group: &'static str, // "S" / "A" / "B"
    pub(crate) r2_group: &'static str, // "S" / "A" / "B"
    pub(crate) eligible_top: bool,     // 打过 S 组（R2/R3）或进季后赛前 10
    pub(crate) seed_rank: usize,       // 常规赛终局顺位 1..=18
}

#[derive(Clone, Debug)]
pub(crate) struct RegPlayerCand {
    pub(crate) aid: usize,
    pub(crate) name: String,
    pub(crate) tid: usize,
    pub(crate) team_name: String,
    pub(crate) lane: usize, // 0..5
    pub(crate) age: i64,
    pub(crate) stat: AthStat,
    pub(crate) tier_mult: f64,
    pub(crate) tier_tag: String,
    pub(crate) eligible_top: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct AllProPick {
    pub(crate) tier: u8, // 1=一阵, 2=二阵, 3=三阵
    pub(crate) lane: usize,
    pub(crate) aid: usize,
    pub(crate) name: String,
    pub(crate) tid: usize,
    pub(crate) team_name: String,
    pub(crate) tier_tag: String,
    pub(crate) score: i64,
    pub(crate) avg_rating_x100: i64,
    pub(crate) win_rate_pct: i64,
    pub(crate) matches: i64,
}

#[derive(Clone, Debug)]
pub(crate) struct LaneKingPick {
    pub(crate) lane: usize,
    pub(crate) name: String,
    pub(crate) tid: usize,
    pub(crate) team_name: String,
    pub(crate) tier_tag: String,
    pub(crate) champ: String,
    pub(crate) summary: String,
}

#[derive(Clone, Debug)]
pub(crate) struct MvpCandidate {
    pub(crate) name: String,
    pub(crate) tid: usize,
    pub(crate) team_name: String,
    pub(crate) lane: usize,
    pub(crate) tier_tag: String,
    pub(crate) champ: String,
    pub(crate) score: i64,
    pub(crate) avg_rating_x100: i64,
    pub(crate) mvp_count: i64,
    pub(crate) win_rate_pct: i64,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct RegularHonorsOut {
    pub(crate) all_pro: Vec<AllProPick>,
    pub(crate) lane_kings: Vec<LaneKingPick>,
    pub(crate) mvp_top3: Vec<MvpCandidate>,
}

/// 纯逻辑：计算一组候选者在给定指标上的分路内百分位（0.0..=100.0）。
fn lane_percentiles(vals: &[f64]) -> Vec<f64> {
    let n = vals.len();
    if n == 0 {
        return Vec::new();
    }
    if n == 1 {
        return vec![100.0];
    }
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| vals[a].total_cmp(&vals[b]));
    let mut out = vec![0.0; n];
    let mut i = 0;
    while i < n {
        let mut j = i + 1;
        while j < n && (vals[order[j]] - vals[order[i]]).abs() < 1e-9 {
            j += 1;
        }
        let avg_pos = ((i + j - 1) as f64) * 0.5;
        let pct = (avg_pos / ((n - 1) as f64)) * 100.0;
        for &idx in &order[i..j] {
            out[idx] = pct;
        }
        i = j;
    }
    out
}

/// 纯逻辑：基于全 18 队候选选手计算 KPL 加权最佳阵容（15 人）、五大分路王与常规赛 MVP Top3。
pub(crate) fn compute_regular_honors_pure(cands: &[RegPlayerCand]) -> RegularHonorsOut {
    let mut out = RegularHonorsOut::default();
    if cands.is_empty() {
        return out;
    }
    // 门槛：常规赛 >= 18 小局；若全联盟尚不足（例如短赛程/单测），平滑退到 >= 6，再退到 >= 1。
    let min_m = if cands.iter().filter(|c| c.stat.matches >= REG_MIN_MATCHES).count() >= 15 {
        REG_MIN_MATCHES
    } else if cands.iter().filter(|c| c.stat.matches >= 6).count() >= 5 {
        6
    } else {
        1
    };
    let pool: Vec<&RegPlayerCand> = cands.iter().filter(|c| c.stat.matches >= min_m).collect();
    if pool.is_empty() {
        return out;
    }

    // 1) KPL 加权最佳阵容（5 路 × 一/二/三阵 = 最多 15 人）
    //    一阵硬性门槛：必须打过 S 组或打进季后赛（eligible_top == true），无合格者才兜底。
    for lane in 0..5 {
        let mut lane_cands: Vec<(&RegPlayerCand, f64)> = pool
            .iter()
            .filter(|c| c.lane == lane)
            .map(|&c| {
                let raw = c.stat.avg_rating() * 100.0
                    + c.stat.win_rate_pct()
                    + c.stat.mvp_rate() * 25.0;
                (c, raw * c.tier_mult)
            })
            .collect();
        lane_cands.sort_by(|a, b| {
            b.1.total_cmp(&a.1)
                .then(b.0.stat.matches.cmp(&a.0.stat.matches))
                .then(a.0.aid.cmp(&b.0.aid))
        });

        let mut chosen: Vec<usize> = Vec::with_capacity(3);
        // 一阵优先从满足 S 组 / 季后赛门槛者中选
        if let Some((first_c, first_sc)) = lane_cands
            .iter()
            .find(|(c, _)| c.eligible_top)
            .or_else(|| lane_cands.first())
            .copied()
        {
            chosen.push(first_c.aid);
            out.all_pro.push(AllProPick {
                tier: 1,
                lane,
                aid: first_c.aid,
                name: first_c.name.clone(),
                tid: first_c.tid,
                team_name: first_c.team_name.clone(),
                tier_tag: first_c.tier_tag.clone(),
                score: first_sc.round() as i64,
                avg_rating_x100: (first_c.stat.avg_rating() * 100.0).round() as i64,
                win_rate_pct: first_c.stat.win_rate_pct().round() as i64,
                matches: first_c.stat.matches,
            });
        }
        for tier in [2u8, 3u8] {
            if let Some((c, sc)) = lane_cands
                .iter()
                .find(|(c, _)| !chosen.contains(&c.aid))
                .copied()
            {
                chosen.push(c.aid);
                out.all_pro.push(AllProPick {
                    tier,
                    lane,
                    aid: c.aid,
                    name: c.name.clone(),
                    tid: c.tid,
                    team_name: c.team_name.clone(),
                    tier_tag: c.tier_tag.clone(),
                    score: sc.round() as i64,
                    avg_rating_x100: (c.stat.avg_rating() * 100.0).round() as i64,
                    win_rate_pct: c.stat.win_rate_pct().round() as i64,
                    matches: c.stat.matches,
                });
            }
        }
    }

    // 2) KPL 五大分路王（分路专属 KPL 百分位权重 × 分组含金量 + 招牌英雄）
    for lane in 0..5 {
        let lc: Vec<&RegPlayerCand> = pool.iter().copied().filter(|c| c.lane == lane).collect();
        if lc.is_empty() {
            continue;
        }
        let m_f = |c: &&RegPlayerCand| c.stat.matches.max(1) as f64;
        let p_rat = lane_percentiles(&lc.iter().map(|c| c.stat.avg_rating()).collect::<Vec<_>>());
        let p_wr = lane_percentiles(&lc.iter().map(|c| c.stat.win_rate_pct()).collect::<Vec<_>>());
        let p_dmg = lane_percentiles(&lc.iter().map(|c| c.stat.dealing / m_f(c)).collect::<Vec<_>>());
        let p_tnk = lane_percentiles(&lc.iter().map(|c| c.stat.tanking / m_f(c)).collect::<Vec<_>>());
        let p_th = lane_percentiles(
            &lc.iter()
                .map(|c| (c.stat.tanking + c.stat.healing) / m_f(c))
                .collect::<Vec<_>>(),
        );
        let p_solo = lane_percentiles(
            &lc.iter()
                .map(|c| c.stat.solo_kill as f64 / m_f(c))
                .collect::<Vec<_>>(),
        );
        let p_ka = lane_percentiles(
            &lc.iter()
                .map(|c| (c.stat.kills + c.stat.assists) as f64 / m_f(c))
                .collect::<Vec<_>>(),
        );
        let p_k = lane_percentiles(&lc.iter().map(|c| c.stat.kills as f64 / m_f(c)).collect::<Vec<_>>());
        let p_a = lane_percentiles(&lc.iter().map(|c| c.stat.assists as f64 / m_f(c)).collect::<Vec<_>>());
        let p_mvp = lane_percentiles(&lc.iter().map(|c| c.stat.mvp_rate()).collect::<Vec<_>>());
        let p_kda = lane_percentiles(&lc.iter().map(|c| c.stat.kda()).collect::<Vec<_>>());

        let mut scored: Vec<(usize, f64)> = (0..lc.len())
            .map(|i| {
                let base = match lane {
                    0 => 0.40 * p_rat[i] + 0.25 * p_tnk[i] + 0.20 * p_solo[i] + 0.15 * p_wr[i],
                    1 => 0.35 * p_rat[i] + 0.25 * p_ka[i] + 0.25 * p_mvp[i] + 0.15 * p_wr[i],
                    2 => 0.35 * p_rat[i] + 0.25 * p_dmg[i] + 0.25 * p_kda[i] + 0.15 * p_wr[i],
                    3 => 0.35 * p_rat[i] + 0.30 * p_dmg[i] + 0.20 * p_k[i] + 0.15 * p_wr[i],
                    _ => 0.35 * p_rat[i] + 0.30 * p_a[i] + 0.20 * p_th[i] + 0.15 * p_wr[i],
                };
                // 与一阵同口径：优先满足 S/季后赛门槛，未达门槛者乘 0.85 压制防 B 组虐菜夺王
                let gate = if lc[i].eligible_top { 1.0 } else { 0.85 };
                (i, base * lc[i].tier_mult * gate)
            })
            .collect();
        scored.sort_by(|a, b| {
            b.1.total_cmp(&a.1)
                .then(lc[b.0].stat.avg_rating().total_cmp(&lc[a.0].stat.avg_rating()))
                .then(lc[a.0].aid.cmp(&lc[b.0].aid))
        });
        let (bi, _bsc) = scored[0];
        let c = lc[bi];
        let mf = c.stat.matches.max(1) as f64;
        let summary = match lane {
            0 => format!(
                "均分 {:.2} · 单杀 {} · 场均承伤 {:.1}k · 胜率 {:.0}%",
                c.stat.avg_rating(),
                c.stat.solo_kill,
                (c.stat.tanking / mf) / 1000.0,
                c.stat.win_rate_pct()
            ),
            1 => format!(
                "均分 {:.2} · 小局MVP {}次 · KDA {:.2} · 胜率 {:.0}%",
                c.stat.avg_rating(),
                c.stat.mvp,
                c.stat.kda(),
                c.stat.win_rate_pct()
            ),
            2 => format!(
                "均分 {:.2} · 场均伤害 {:.1}k · KDA {:.2} · 胜率 {:.0}%",
                c.stat.avg_rating(),
                (c.stat.dealing / mf) / 1000.0,
                c.stat.kda(),
                c.stat.win_rate_pct()
            ),
            3 => format!(
                "均分 {:.2} · 场均伤害 {:.1}k · 场均击杀 {:.1} · 胜率 {:.0}%",
                c.stat.avg_rating(),
                (c.stat.dealing / mf) / 1000.0,
                c.stat.kills as f64 / mf,
                c.stat.win_rate_pct()
            ),
            _ => format!(
                "均分 {:.2} · 场均助攻 {:.1} · 承伤治疗 {:.1}k · 胜率 {:.0}%",
                c.stat.avg_rating(),
                c.stat.assists as f64 / mf,
                ((c.stat.tanking + c.stat.healing) / mf) / 1000.0,
                c.stat.win_rate_pct()
            ),
        };
        out.lane_kings.push(LaneKingPick {
            lane,
            name: c.name.clone(),
            tid: c.tid,
            team_name: c.team_name.clone(),
            tier_tag: c.tier_tag.clone(),
            champ: c.stat.signature_champion(),
            summary,
        });
    }

    // 3) KPL 常规赛 MVP（含 Top 3 候选得分，严格限制 S 组 / 季后赛门槛）
    let elig: Vec<&RegPlayerCand> = pool.iter().copied().filter(|c| c.eligible_top).collect();
    let mvp_pool = if elig.is_empty() { &pool } else { &elig };
    let mut mvp_scored: Vec<(&RegPlayerCand, f64)> = mvp_pool
        .iter()
        .map(|&c| {
            let raw = c.stat.avg_rating() * 45.0
                + (c.stat.mvp as f64) * 12.0
                + c.stat.win_rate_pct() * 0.8;
            (c, raw * c.tier_mult)
        })
        .collect();
    mvp_scored.sort_by(|a, b| {
        b.1.total_cmp(&a.1)
            .then(b.0.stat.mvp.cmp(&a.0.stat.mvp))
            .then(a.0.aid.cmp(&b.0.aid))
    });
    for (c, sc) in mvp_scored.into_iter().take(3) {
        out.mvp_top3.push(MvpCandidate {
            name: c.name.clone(),
            tid: c.tid,
            team_name: c.team_name.clone(),
            lane: c.lane,
            tier_tag: c.tier_tag.clone(),
            champ: c.stat.signature_champion(),
            score: sc.round() as i64,
            avg_rating_x100: (c.stat.avg_rating() * 100.0).round() as i64,
            mvp_count: c.stat.mvp,
            win_rate_pct: c.stat.win_rate_pct().round() as i64,
        });
    }
    out
}

/// 纯逻辑：将 `AllProPick` 列表序列化为 0.8.0 原生 `AllProSelection` JSON。
pub(crate) fn build_all_pro_selection_json(date: &str, picks: &[AllProPick]) -> String {
    let entries: Vec<JVal> = picks
        .iter()
        .map(|p| {
            let pos = LANE_ENUM_JSON.get(p.lane).copied().unwrap_or("Top");
            JVal::Obj(vec![
                ("athlete_id".into(), JVal::Int(p.aid as i64)),
                ("team_id".into(), JVal::Int(p.tid as i64)),
                ("position".into(), JVal::Str(pos.into())),
                ("team_rank".into(), JVal::Int(p.tier as i64)),
                ("matches".into(), JVal::Int(p.matches)),
                ("average_rating_x100".into(), JVal::Int(p.avg_rating_x100)),
                ("win_rate_pct".into(), JVal::Int(p.win_rate_pct)),
                ("reporter_bonus".into(), JVal::Int(0)),
                ("score".into(), JVal::Int(p.score)),
                ("fan_gain".into(), JVal::Int(0)),
                ("prize_money".into(), JVal::Float(0.0)),
            ])
        })
        .collect();
    let root = JVal::Obj(vec![
        ("date".into(), JVal::Str(date.into())),
        ("entries".into(), JVal::Arr(entries)),
    ]);
    jval_to_string(&root)
}

/// 去重写入 `Athlete.career_awards`：若该选手已有同 `(year, league_cid, category)` 记录则跳过。
pub(crate) fn push_athlete_league_award(
    ctx: &mut StableServerCtx<'_>,
    aid: usize,
    year: i32,
    league_id: usize,
    league_type: &str,
    comp_id: usize,
    category: &str,
    value: i64,
) -> bool {
    let raw = ctx
        .athlete_get_json(aid, "career_awards")
        .unwrap_or_else(|| "[]".into());
    let mut arr = match jval_parse(&raw) {
        Some(JVal::Arr(v)) => v,
        _ => Vec::new(),
    };
    let exists = arr.iter().any(|item| {
        let y_ok = item.get("year").and_then(JVal::as_i64) == Some(year as i64);
        let cat_ok = item.get("category").and_then(JVal::as_str) == Some(category);
        let cid_ok = item
            .get("scope")
            .and_then(|s| s.get("League"))
            .and_then(|l| l.get("competition_id"))
            .and_then(JVal::as_i64)
            == Some(comp_id as i64);
        y_ok && cat_ok && cid_ok
    });
    if exists {
        return false;
    }
    let rec = JVal::Obj(vec![
        ("year".into(), JVal::Int(year as i64)),
        (
            "scope".into(),
            JVal::Obj(vec![(
                "League".into(),
                JVal::Obj(vec![
                    ("league_id".into(), JVal::Int(league_id as i64)),
                    ("league_type".into(), JVal::Str(league_type.into())),
                    ("competition_id".into(), JVal::Int(comp_id as i64)),
                ]),
            )]),
        ),
        ("category".into(), JVal::Str(category.into())),
        ("value".into(), JVal::Int(value)),
        ("fan_gain".into(), JVal::Int(0)),
    ]);
    arr.push(rec);
    let json = jval_to_string(&JVal::Arr(arr));
    ctx.athlete_set_json(aid, "career_awards", &json)
}

// ============================ MatchReplay 统计聚合（季后赛 MVP / 各项 FMVP） ============================

#[derive(Clone, Debug, Default)]
pub(crate) struct ReplayAthPerf {
    pub(crate) aid: usize,
    pub(crate) tid: usize,
    pub(crate) lane: usize,
    pub(crate) sets: i64,
    pub(crate) wins: i64,
    pub(crate) kills: i64,
    pub(crate) deaths: i64,
    pub(crate) assists: i64,
    pub(crate) rating_sum: f64,
    pub(crate) mvp_sets: i64,
    pub(crate) dealing_sum: f64,
    pub(crate) champ_sets: HashMap<String, (i64, i64, f64)>, // champ -> (sets, wins, rating_sum)
}

impl ReplayAthPerf {
    pub(crate) fn avg_rating(&self) -> f64 {
        if self.sets <= 0 {
            0.0
        } else {
            self.rating_sum / self.sets as f64
        }
    }

    pub(crate) fn kda_str(&self) -> String {
        if self.sets <= 0 {
            return "-".into();
        }
        let s = self.sets as f64;
        format!(
            "{:.1}/{:.1}/{:.1}",
            self.kills as f64 / s,
            self.deaths as f64 / s,
            self.assists as f64 / s
        )
    }

    pub(crate) fn signature_champion(&self) -> String {
        let mut best: Option<(&String, i64, i64, f64)> = None;
        for (ch, &(st, w, rs)) in &self.champ_sets {
            if st <= 0 {
                continue;
            }
            let sc = w * 120 + st * 50;
            let avg_r = rs / st as f64;
            if best.map_or(true, |(bc, bs, bw, br)| {
                sc > bs
                    || (sc == bs && w > bw)
                    || (sc == bs && w == bw && avg_r > br)
                    || (sc == bs && w == bw && (avg_r - br).abs() < 1e-6 && ch < bc)
            }) {
                best = Some((ch, sc, w, avg_r));
            }
        }
        best.map(|(c, _, _, _)| c.clone()).unwrap_or_default()
    }
}

fn parse_position_str(s: &str) -> usize {
    match s {
        "Top" | "top" => 0,
        "Jungle" | "jungle" => 1,
        "Mid" | "mid" => 2,
        "Bottom" | "bottom" => 3,
        "Support" | "support" => 4,
        _ => 0,
    }
}

/// 纯逻辑：解析一条 `MatchReplayData` JSON 并累加进 `perfs`（含单局胜方 MVP 自动识别）。
pub(crate) fn accumulate_replay_json(raw: &str, perfs: &mut HashMap<usize, ReplayAthPerf>) {
    let Some(doc) = jval_parse(raw) else { return };
    let blue_tid = doc.get("blue_team_id").and_then(JVal::as_i64).unwrap_or(-1);
    let red_tid = doc.get("red_team_id").and_then(JVal::as_i64).unwrap_or(-1);
    let blue_win = doc
        .get("blue_team_win")
        .and_then(JVal::as_bool)
        .unwrap_or(false);

    for (team_key, tid_i, won) in [
        ("blue_team", blue_tid, blue_win),
        ("red_team", red_tid, !blue_win),
    ] {
        let Ok(tid) = usize::try_from(tid_i) else {
            continue;
        };
        let Some(players) = doc.get(team_key).and_then(JVal::as_arr) else {
            continue;
        };
        let mut best_win_mvp: Option<(usize, f64)> = None;
        for pl in players {
            let Some(aid_i) = pl.get("athlete_id").and_then(JVal::as_i64) else {
                continue;
            };
            let Ok(aid) = usize::try_from(aid_i) else {
                continue;
            };
            let lane = pl
                .get("position")
                .and_then(JVal::as_str)
                .map(parse_position_str)
                .unwrap_or(0);
            let champ = pl
                .get("champion")
                .and_then(JVal::as_str)
                .unwrap_or("")
                .to_string();
            let st = pl.get("statistics");
            let kills = st.and_then(|x| x.get("kills").or_else(|| x.get("kill"))).and_then(JVal::as_i64).unwrap_or(0);
            let deaths = st.and_then(|x| x.get("deaths").or_else(|| x.get("death"))).and_then(JVal::as_i64).unwrap_or(0);
            let assists = st.and_then(|x| x.get("assists").or_else(|| x.get("assist"))).and_then(JVal::as_i64).unwrap_or(0);
            let dealing = st.and_then(|x| x.get("dealing")).and_then(JVal::as_f64).unwrap_or(0.0);
            let mut rating = st.and_then(|x| x.get("rating")).and_then(JVal::as_f64).unwrap_or(0.0);
            if rating <= 0.0 {
                // 若 replay 未直接写 rating，按 KDA 与胜负估算单局评分（保证兜底不退化成 0）
                let kda = ((kills + assists) as f64) / (deaths.max(1) as f64);
                rating = (5.0 + kda.min(10.0) * 0.42 + if won { 0.8 } else { 0.0 }).clamp(3.0, 10.0);
            }
            let explicit_mvp = st.and_then(|x| x.get("mvp")).and_then(JVal::as_i64).unwrap_or(0);

            let e = perfs.entry(aid).or_insert_with(|| ReplayAthPerf {
                aid,
                tid,
                lane,
                ..ReplayAthPerf::default()
            });
            e.tid = tid;
            e.lane = lane;
            e.sets += 1;
            if won {
                e.wins += 1;
            }
            e.kills += kills;
            e.deaths += deaths;
            e.assists += assists;
            e.rating_sum += rating;
            e.dealing_sum += dealing;
            if explicit_mvp > 0 {
                e.mvp_sets += explicit_mvp;
            }
            if !champ.is_empty() {
                let ce = e.champ_sets.entry(champ).or_insert((0, 0, 0.0));
                ce.0 += 1;
                if won {
                    ce.1 += 1;
                }
                ce.2 += rating;
            }
            if won && explicit_mvp == 0 {
                if best_win_mvp.map_or(true, |(_, br)| rating > br) {
                    best_win_mvp = Some((aid, rating));
                }
            }
        }
        if let Some((mvp_aid, _)) = best_win_mvp {
            if let Some(e) = perfs.get_mut(&mvp_aid) {
                e.mvp_sets += 1;
            }
        }
    }
}

/// 扫描一批 `Match` 的全部 `MatchReplay` 记录并聚合选手表现。
pub(crate) fn aggregate_match_replays(
    ctx: &StableServerCtx<'_>,
    mids: &[usize],
) -> HashMap<usize, ReplayAthPerf> {
    let mut perfs = HashMap::new();
    for &mid in mids {
        let Some(rj) = ctx.record_get_json(RecordKindV1::Match, mid, "replays") else {
            continue;
        };
        for rid in parse_ids(&rj) {
            if let Some(raw) = ctx.record_get_json(RecordKindV1::MatchReplay, rid, "") {
                accumulate_replay_json(&raw, &mut perfs);
            }
        }
    }
    perfs
}

/// 从 `perfs` 中挑选综合统治力最高者（`only_team` = `Some(champ_tid)` 时用于总决赛/杯赛 FMVP）。
pub(crate) fn pick_replay_mvp(
    perfs: &HashMap<usize, ReplayAthPerf>,
    only_team: Option<usize>,
) -> Option<&ReplayAthPerf> {
    let mut best: Option<(&ReplayAthPerf, f64)> = None;
    for p in perfs.values() {
        if p.sets <= 0 {
            continue;
        }
        if let Some(t) = only_team {
            if p.tid != t {
                continue;
            }
        }
        let sc = p.avg_rating() * 50.0 + (p.mvp_sets as f64) * 18.0 + (p.wins as f64) * 6.0;
        if best.map_or(true, |(bp, bs)| {
            sc > bs || ((sc - bs).abs() < 1e-6 && p.aid < bp.aid)
        }) {
            best = Some((p, sc));
        }
    }
    best.map(|(p, _)| p)
}

// ============================ 服务端归档模型 & 线协议（kpl_honor_board） ============================

#[derive(Clone, Debug, Default)]
pub(crate) struct HonorEvent {
    pub(crate) id: String,       // split:2026:Spring:1000 | cup:2026:Masters:12 | annual:2026
    pub(crate) kind: String,     // "split" | "cup" | "annual"
    pub(crate) year: i32,
    pub(crate) title: String,    // "2026 KPL 春季赛" / "2026 世界挑战者杯" / "2026 KPL 年度荣耀盛典"
    pub(crate) stage: String,    // "reg" | "final"
    pub(crate) champ_tid: usize,
    pub(crate) champ_name: String,
    pub(crate) runner_tid: usize,
    pub(crate) runner_name: String,
    pub(crate) final_score: String,
    // FMVP（冠军队总决赛/杯赛决赛最佳，含招牌英雄）
    pub(crate) fmvp_name: String,
    pub(crate) fmvp_tid: usize,
    pub(crate) fmvp_team: String,
    pub(crate) fmvp_lane: usize,
    pub(crate) fmvp_champ: String,
    pub(crate) fmvp_stat: String,
    // 常规赛 MVP + Top3
    pub(crate) reg_mvp_name: String,
    pub(crate) reg_mvp_tid: usize,
    pub(crate) reg_mvp_team: String,
    pub(crate) reg_mvp_lane: usize,
    pub(crate) reg_mvp_champ: String,
    pub(crate) reg_mvp_stat: String,
    pub(crate) reg_mvp_top3: String,
    // 季后赛 MVP（全 15 场）
    pub(crate) po_mvp_name: String,
    pub(crate) po_mvp_tid: usize,
    pub(crate) po_mvp_team: String,
    pub(crate) po_mvp_champ: String,
    pub(crate) po_mvp_stat: String,
    // 最佳新秀
    pub(crate) rookie_name: String,
    pub(crate) rookie_tid: usize,
    pub(crate) rookie_team: String,
    pub(crate) rookie_stat: String,
    // 最佳突破战队（黑马奖）
    pub(crate) darkhorse_tid: usize,
    pub(crate) darkhorse_team: String,
    pub(crate) darkhorse_note: String,
    // 最佳主教练
    pub(crate) coach_name: String,
    pub(crate) coach_tid: usize,
    pub(crate) coach_team: String,
    pub(crate) coach_is_player: bool,
    pub(crate) coach_note: String,
    // 席位赛变动简报（若有）
    pub(crate) seat_note: String,
    // 五大分路王（lane, name, tid, team, tier_tag, champ, summary）
    pub(crate) lane_kings: Vec<(usize, String, usize, String, String, String, String)>,
    // 最佳阵容（tier 1..3, lane 0..5, name, tid, team, tier_tag, score, avg_rating_x100, wr）
    pub(crate) all_pro: Vec<(u8, usize, String, usize, String, String, i64, i64, i64)>,
}

impl HonorEvent {
    pub(crate) fn serialize(&self) -> String {
        let mut s = String::new();
        let c = tsv_clean;
        s.push_str(&format!(
            "EV\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            c(&self.id),
            c(&self.kind),
            self.year,
            c(&self.title),
            c(&self.stage),
            self.champ_tid,
            c(&self.champ_name),
            self.runner_tid,
            c(&self.runner_name),
            c(&self.final_score),
        ));
        if !self.fmvp_name.is_empty() {
            s.push_str(&format!(
                "FMVP\t{}\t{}\t{}\t{}\t{}\t{}\n",
                c(&self.fmvp_name),
                self.fmvp_tid,
                c(&self.fmvp_team),
                self.fmvp_lane,
                c(&self.fmvp_champ),
                c(&self.fmvp_stat),
            ));
        }
        if !self.reg_mvp_name.is_empty() {
            s.push_str(&format!(
                "RMVP\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                c(&self.reg_mvp_name),
                self.reg_mvp_tid,
                c(&self.reg_mvp_team),
                self.reg_mvp_lane,
                c(&self.reg_mvp_champ),
                c(&self.reg_mvp_stat),
                c(&self.reg_mvp_top3),
            ));
        }
        if !self.po_mvp_name.is_empty() {
            s.push_str(&format!(
                "PMVP\t{}\t{}\t{}\t{}\t{}\n",
                c(&self.po_mvp_name),
                self.po_mvp_tid,
                c(&self.po_mvp_team),
                c(&self.po_mvp_champ),
                c(&self.po_mvp_stat),
            ));
        }
        if !self.rookie_name.is_empty() {
            s.push_str(&format!(
                "ROOK\t{}\t{}\t{}\t{}\n",
                c(&self.rookie_name),
                self.rookie_tid,
                c(&self.rookie_team),
                c(&self.rookie_stat),
            ));
        }
        if !self.darkhorse_team.is_empty() {
            s.push_str(&format!(
                "DARK\t{}\t{}\t{}\n",
                self.darkhorse_tid,
                c(&self.darkhorse_team),
                c(&self.darkhorse_note),
            ));
        }
        if !self.coach_name.is_empty() {
            s.push_str(&format!(
                "COACH\t{}\t{}\t{}\t{}\t{}\n",
                c(&self.coach_name),
                self.coach_tid,
                c(&self.coach_team),
                if self.coach_is_player { "1" } else { "0" },
                c(&self.coach_note),
            ));
        }
        if !self.seat_note.is_empty() {
            s.push_str(&format!("SEAT\t{}\n", c(&self.seat_note)));
        }
        for (lane, name, tid, team, tag, champ, sum) in &self.lane_kings {
            s.push_str(&format!(
                "LK\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                lane,
                c(name),
                tid,
                c(team),
                c(tag),
                c(champ),
                c(sum),
            ));
        }
        for (tier, lane, name, tid, team, tag, score, avg_x100, wr) in &self.all_pro {
            s.push_str(&format!(
                "AP\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                tier,
                lane,
                c(name),
                tid,
                c(team),
                c(tag),
                score,
                avg_x100,
                wr,
            ));
        }
        s
    }

    pub(crate) fn parse_all(raw: &str) -> Vec<HonorEvent> {
        let mut out: Vec<HonorEvent> = Vec::new();
        for line in raw.lines() {
            let f: Vec<&str> = line.split('\t').collect();
            match f.first().copied().unwrap_or("") {
                "EV" if f.len() >= 11 => {
                    out.push(HonorEvent {
                        id: f[1].to_string(),
                        kind: f[2].to_string(),
                        year: f[3].parse().unwrap_or(2026),
                        title: f[4].to_string(),
                        stage: f[5].to_string(),
                        champ_tid: f[6].parse().unwrap_or(usize::MAX),
                        champ_name: f[7].to_string(),
                        runner_tid: f[8].parse().unwrap_or(usize::MAX),
                        runner_name: f[9].to_string(),
                        final_score: f[10].to_string(),
                        ..HonorEvent::default()
                    });
                }
                "FMVP" if f.len() >= 7 => {
                    if let Some(ev) = out.last_mut() {
                        ev.fmvp_name = f[1].to_string();
                        ev.fmvp_tid = f[2].parse().unwrap_or(usize::MAX);
                        ev.fmvp_team = f[3].to_string();
                        ev.fmvp_lane = f[4].parse().unwrap_or(0);
                        ev.fmvp_champ = f[5].to_string();
                        ev.fmvp_stat = f[6].to_string();
                    }
                }
                "RMVP" if f.len() >= 8 => {
                    if let Some(ev) = out.last_mut() {
                        ev.reg_mvp_name = f[1].to_string();
                        ev.reg_mvp_tid = f[2].parse().unwrap_or(usize::MAX);
                        ev.reg_mvp_team = f[3].to_string();
                        ev.reg_mvp_lane = f[4].parse().unwrap_or(0);
                        ev.reg_mvp_champ = f[5].to_string();
                        ev.reg_mvp_stat = f[6].to_string();
                        ev.reg_mvp_top3 = f[7].to_string();
                    }
                }
                "PMVP" if f.len() >= 6 => {
                    if let Some(ev) = out.last_mut() {
                        ev.po_mvp_name = f[1].to_string();
                        ev.po_mvp_tid = f[2].parse().unwrap_or(usize::MAX);
                        ev.po_mvp_team = f[3].to_string();
                        ev.po_mvp_champ = f[4].to_string();
                        ev.po_mvp_stat = f[5].to_string();
                    }
                }
                "ROOK" if f.len() >= 5 => {
                    if let Some(ev) = out.last_mut() {
                        ev.rookie_name = f[1].to_string();
                        ev.rookie_tid = f[2].parse().unwrap_or(usize::MAX);
                        ev.rookie_team = f[3].to_string();
                        ev.rookie_stat = f[4].to_string();
                    }
                }
                "DARK" if f.len() >= 4 => {
                    if let Some(ev) = out.last_mut() {
                        ev.darkhorse_tid = f[1].parse().unwrap_or(usize::MAX);
                        ev.darkhorse_team = f[2].to_string();
                        ev.darkhorse_note = f[3].to_string();
                    }
                }
                "COACH" if f.len() >= 6 => {
                    if let Some(ev) = out.last_mut() {
                        ev.coach_name = f[1].to_string();
                        ev.coach_tid = f[2].parse().unwrap_or(usize::MAX);
                        ev.coach_team = f[3].to_string();
                        ev.coach_is_player = f[4] == "1";
                        ev.coach_note = f[5].to_string();
                    }
                }
                "SEAT" if f.len() >= 2 => {
                    if let Some(ev) = out.last_mut() {
                        ev.seat_note = f[1].to_string();
                    }
                }
                "LK" if f.len() >= 8 => {
                    if let Some(ev) = out.last_mut() {
                        ev.lane_kings.push((
                            f[1].parse().unwrap_or(0),
                            f[2].to_string(),
                            f[3].parse().unwrap_or(usize::MAX),
                            f[4].to_string(),
                            f[5].to_string(),
                            f[6].to_string(),
                            f[7].to_string(),
                        ));
                    }
                }
                "AP" if f.len() >= 10 => {
                    if let Some(ev) = out.last_mut() {
                        ev.all_pro.push((
                            f[1].parse().unwrap_or(1),
                            f[2].parse().unwrap_or(0),
                            f[3].to_string(),
                            f[4].parse().unwrap_or(usize::MAX),
                            f[5].to_string(),
                            f[6].to_string(),
                            f[7].parse().unwrap_or(0),
                            f[8].parse().unwrap_or(0),
                            f[9].parse().unwrap_or(0),
                        ));
                    }
                }
                _ => {}
            }
        }
        out
    }
}

/// 将单个 `HonorEvent` 持久化并刷新客户端读取的总表 `HONOR_BOARD_KEY`。
pub(crate) fn upsert_honor_event(ctx: &mut StableServerCtx<'_>, ev: &HonorEvent) {
    let key = format!("{}{}", HONOR_EVENT_PREFIX, ev.id);
    let ser = ev.serialize();
    if ctx.save_get_string(&key).as_deref() != Some(ser.as_str()) {
        ctx.save_set_string(&key, &ser);
    }
    let mut ids: Vec<String> = ctx
        .save_get_string(HONOR_INDEX_KEY)
        .map(|s| {
            s.lines()
                .map(str::trim)
                .filter(|x| !x.is_empty())
                .map(String::from)
                .collect()
        })
        .unwrap_or_default();
    if !ids.iter().any(|x| x == &ev.id) {
        ids.push(ev.id.clone());
        ctx.save_set_string(HONOR_INDEX_KEY, &ids.join("\n"));
    }
    publish_honor_board(ctx);
}

/// 读取指定 id 的归档荣誉事件。
pub(crate) fn load_honor_event(ctx: &StableServerCtx<'_>, id: &str) -> Option<HonorEvent> {
    let raw = ctx.save_get_string(&format!("{}{}", HONOR_EVENT_PREFIX, id))?;
    HonorEvent::parse_all(&raw).into_iter().next()
}

/// 聚合全部归档事件落盘到 `kpl_honor_board`（供客户端「荣誉殿堂」与「颁奖盛典」一次读取）。
pub(crate) fn publish_honor_board(ctx: &mut StableServerCtx<'_>) {
    let ids: Vec<String> = ctx
        .save_get_string(HONOR_INDEX_KEY)
        .map(|s| {
            s.lines()
                .map(str::trim)
                .filter(|x| !x.is_empty())
                .map(String::from)
                .collect()
        })
        .unwrap_or_default();
    let mut out = String::from("v1\n");
    for id in &ids {
        if let Some(raw) = ctx.save_get_string(&format!("{}{}", HONOR_EVENT_PREFIX, id)) {
            out.push_str(&raw);
        }
    }
    if ctx.save_get_string(HONOR_BOARD_KEY).as_deref() != Some(out.as_str()) {
        ctx.save_set_string(HONOR_BOARD_KEY, &out);
    }
}

/// 标记一场新的 KPL 颁奖盛典待观看（若该 `event_id` 已经看过则不重复弹）。
pub(crate) fn queue_gala_if_unseen(ctx: &mut StableServerCtx<'_>, event_id: &str) {
    let seen: HashSet<String> = ctx
        .save_get_string(GALA_SEEN_KEY)
        .map(|s| s.lines().map(|l| l.trim().to_string()).collect())
        .unwrap_or_default();
    if seen.contains(event_id) {
        return;
    }
    if ctx.save_get_string(GALA_PENDING_KEY).as_deref() != Some(event_id) {
        ctx.save_set_string(GALA_PENDING_KEY, event_id);
    }
}

/// 客户端处理完邀请函或看完盛典后发回 `kpl.gala.seen` 时消掉待看标记。
pub(crate) fn mark_gala_seen(ctx: &mut StableServerCtx<'_>, event_id: &str) {
    let eid = event_id.trim();
    if eid.is_empty() {
        return;
    }
    let mut seen: Vec<String> = ctx
        .save_get_string(GALA_SEEN_KEY)
        .map(|s| {
            s.lines()
                .map(str::trim)
                .filter(|x| !x.is_empty())
                .map(String::from)
                .collect()
        })
        .unwrap_or_default();
    if !seen.iter().any(|x| x == eid) {
        seen.push(eid.to_string());
        ctx.save_set_string(GALA_SEEN_KEY, &seen.join("\n"));
    }
    if ctx.save_get_string(GALA_PENDING_KEY).as_deref() == Some(eid) {
        ctx.save_remove_key(GALA_PENDING_KEY);
    }
}

// ============================ 服务端辅助查询 ============================

fn athlete_team_id(ctx: &StableServerCtx<'_>, aid: usize) -> Option<usize> {
    ctx.record_get_json(RecordKindV1::Athlete, aid, "contract.InContract.team_id")
        .and_then(|s| s.trim().parse::<usize>().ok())
}

fn athlete_display_name(ctx: &StableServerCtx<'_>, aid: usize) -> String {
    ctx.record_get_string(RecordKindV1::Athlete, aid, "name")
        .unwrap_or_else(|| format!("选手#{aid}"))
}

fn lane_to_idx(l: Lane) -> usize {
    match l {
        Lane::Top => 0,
        Lane::Jungle => 1,
        Lane::Mid => 2,
        Lane::Bottom => 3,
        Lane::Support => 4,
    }
}

fn comp_split_type(ctx: &StableServerCtx<'_>, cid: usize) -> (&'static str, &'static str) {
    let ty = ctx
        .record_get_string(RecordKindV1::LeagueCompetition, cid, "league_type")
        .unwrap_or_default();
    if ty.eq_ignore_ascii_case("Summer") {
        ("Summer", "夏季赛")
    } else {
        ("Spring", "春季赛")
    }
}

fn comp_year_i32(ctx: &StableServerCtx<'_>, cid: usize) -> i32 {
    if let Some(mids) = comp_mids(ctx, cid) {
        for &m in mids.iter().take(45) {
            let d = match_date(ctx, m);
            if d.len() >= 4 && !d.starts_with("2099") {
                if let Ok(y) = d[..4].parse::<i32>() {
                    return y;
                }
            }
        }
    }
    current_season_year(ctx)
        .and_then(|y| y.parse::<i32>().ok())
        .unwrap_or(2026)
}

/// 推算当季 18 支 KPL 真队的三轮分组信息、权重系数与一阵/MVP 资格门槛。
fn build_team_tier_infos(
    ctx: &StableServerCtx<'_>,
    c: SabComps,
    s_tag: usize,
    a_tag: usize,
    b_tag: usize,
    fillers: &HashSet<usize>,
) -> HashMap<usize, TeamTierInfo> {
    let r2_s: HashSet<usize> = save_id_list(ctx, &format!("rr_rank_{}_2", s_tag))
        .unwrap_or_default()
        .into_iter()
        .collect();
    let r2_a: HashSet<usize> = save_id_list(ctx, &format!("rr_rank_{}_2", a_tag))
        .unwrap_or_default()
        .into_iter()
        .collect();
    let r2_b: HashSet<usize> = save_id_list(ctx, &format!("rr_rank_{}_2", b_tag))
        .unwrap_or_default()
        .into_iter()
        .collect();

    // 第三轮终局分组名次：优先用季后赛快照 `po_s / po_a / po_b`，缺则从 standings_ranked 取
    let r3_s: Vec<usize> = save_id_list(ctx, &format!("po_s_{}", s_tag))
        .unwrap_or_else(|| {
            standings_ranked(ctx, c.s)
                .into_iter()
                .map(|r| r.team)
                .filter(|t| !fillers.contains(t))
                .collect()
        })
        .into_iter()
        .filter(|t| !fillers.contains(t))
        .take(6)
        .collect();
    let r3_a: Vec<usize> = save_id_list(ctx, &format!("po_a_{}", s_tag))
        .unwrap_or_else(|| {
            standings_ranked(ctx, c.a)
                .into_iter()
                .map(|r| r.team)
                .filter(|t| !fillers.contains(t))
                .collect()
        })
        .into_iter()
        .filter(|t| !fillers.contains(t))
        .take(6)
        .collect();
    let r3_b: Vec<usize> = save_id_list(ctx, &format!("po_b_{}", s_tag))
        .unwrap_or_else(|| {
            standings_ranked(ctx, c.b)
                .into_iter()
                .map(|r| r.team)
                .filter(|t| !fillers.contains(t))
                .collect()
        })
        .into_iter()
        .filter(|t| !fillers.contains(t))
        .take(6)
        .collect();

    let mut out = HashMap::new();
    let mut all_ordered: Vec<(usize, &'static str, usize)> = Vec::new();
    for (i, &t) in r3_s.iter().enumerate() {
        all_ordered.push((t, "S", i + 1));
    }
    for (i, &t) in r3_a.iter().enumerate() {
        all_ordered.push((t, "A", 7 + i));
    }
    for (i, &t) in r3_b.iter().enumerate() {
        all_ordered.push((t, "B", 13 + i));
    }

    let w_of = |g: &str| match g {
        "S" => 1.15,
        "A" => 1.00,
        _ => 0.85,
    };

    for (tid, r3_g, seed_rank) in all_ordered {
        let r2_g = if r2_s.contains(&tid) {
            "S"
        } else if r2_a.contains(&tid) {
            "A"
        } else if r2_b.contains(&tid) {
            "B"
        } else {
            r3_g
        };
        // 第 1 轮均等 1.00，第 2/3 轮按 S(1.15)/A(1.00)/B(0.85)，第三轮多占一点权重以反映巅峰强度
        let mult = 0.25 * 1.00 + 0.35 * w_of(r2_g) + 0.40 * w_of(r3_g);
        let in_playoffs = seed_rank <= 10; // S1-S6 + A1-A4
        let eligible_top = r3_g == "S" || r2_g == "S" || in_playoffs;
        out.insert(
            tid,
            TeamTierInfo {
                mult,
                r3_group: r3_g,
                r2_group: r2_g,
                eligible_top,
                seed_rank,
            },
        );
    }
    out
}

/// 把全 18 队三轮+卡位赛统计合并进 `S.statistics`，并评选当季 KPL 最佳阵容、五大分路王、常规赛 MVP。
pub(crate) fn maybe_merge_stats_and_regular_honors(ctx: &mut StableServerCtx<'_>) {
    let Some(c) = sab_comps(ctx).or_else(|| sab_comps_all(ctx)) else {
        return;
    };
    let (Some(s_mids), Some(a_mids), Some(b_mids)) = (
        comp_mids(ctx, c.s),
        comp_mids(ctx, c.a),
        comp_mids(ctx, c.b),
    ) else {
        return;
    };
    if s_mids.len() < 45 || a_mids.len() < 45 || b_mids.len() < 45 {
        return;
    }
    let tag = s_mids[0];
    let done_key = format!("stats_merged_{}", tag);
    if ctx.save_get_string(&done_key).is_some() {
        return;
    }
    // 必须等 S/A/B 三个容器 45 场常规赛全部打完再合流
    let all_rr_done = s_mids[..45].iter().all(|m| is_played(ctx, *m))
        && a_mids[..45].iter().all(|m| is_played(ctx, *m))
        && b_mids[..45].iter().all(|m| is_played(ctx, *m));
    if !all_rr_done {
        return;
    }
    // 保护已完赛老存档：若 S 已 finalized 且已有非空 all_pro，不篡改历史容器
    if is_finalized(ctx, c.s) {
        let cur_ap = ctx
            .record_get_json(RecordKindV1::LeagueCompetition, c.s, "all_pro")
            .unwrap_or_default();
        if !all_pro_is_unset(Some(&cur_ap)) && cur_ap.trim() != ALL_PRO_SENTINEL {
            ctx.save_set_string(&done_key, "old");
            return;
        }
    }

    let fillers: HashSet<usize> = filler_ids(ctx).into_iter().collect();
    let real_kpl: HashSet<usize> = all_real_kpl_team_ids(ctx).into_iter().collect();
    // 建立全 KPL 选手归属映射（只扫一次 Athlete 表）
    let mut ath_team: HashMap<usize, usize> = HashMap::new();
    let mut ath_meta: HashMap<usize, (String, usize, i64)> = HashMap::new();
    for aid in ctx.record_ids(RecordKindV1::Athlete) {
        let Some(tid) = athlete_team_id(ctx, aid) else {
            continue;
        };
        ath_team.insert(aid, tid);
        if real_kpl.contains(&tid) {
            let name = athlete_display_name(ctx, aid);
            let lane = lane_to_idx(lane_of(ctx, aid));
            let age = ctx.athlete_get_i64(aid, "age").unwrap_or(20);
            ath_meta.insert(aid, (name, lane, age));
        }
    }

    let s_stat = ctx
        .record_get_json(RecordKindV1::LeagueCompetition, c.s, "statistics")
        .unwrap_or_else(|| "{}".into());
    let a_stat = ctx
        .record_get_json(RecordKindV1::LeagueCompetition, c.a, "statistics")
        .unwrap_or_else(|| "{}".into());
    let b_stat = ctx
        .record_get_json(RecordKindV1::LeagueCompetition, c.b, "statistics")
        .unwrap_or_else(|| "{}".into());

    let Some((merged_json, merged_map)) =
        merge_competition_statistics(&s_stat, &a_stat, &b_stat, &fillers, &ath_team)
    else {
        ctx.save_set_string(&done_key, "empty");
        return;
    };

    // 1) 写回 S.statistics（全 18 队三轮+卡位赛无损合流）
    rec_set_json(
        ctx,
        RecordKindV1::LeagueCompetition,
        c.s,
        "statistics",
        &merged_json,
    );

    // 2) 计算三轮分组含金量权重 & 组装候选池
    let tiers = build_team_tier_infos(ctx, c, tag, a_mids[0], b_mids[0], &fillers);
    let mut cands: Vec<RegPlayerCand> = Vec::new();
    for (aid, (tid_hint, stat)) in &merged_map {
        let tid = ath_team.get(aid).copied().unwrap_or(*tid_hint);
        if fillers.contains(&tid) || tid == usize::MAX {
            continue;
        }
        let (name, lane, age) = ath_meta.get(aid).cloned().unwrap_or_else(|| {
            (
                athlete_display_name(ctx, *aid),
                lane_to_idx(lane_of(ctx, *aid)),
                ctx.athlete_get_i64(*aid, "age").unwrap_or(20),
            )
        });
        let ti = tiers.get(&tid);
        cands.push(RegPlayerCand {
            aid: *aid,
            name,
            tid,
            team_name: team_name(ctx, tid),
            lane,
            age,
            stat: stat.clone(),
            tier_mult: ti.map(|x| x.mult).unwrap_or(1.0),
            tier_tag: ti.map(|x| x.r3_group.to_string()).unwrap_or_else(|| "A".into()),
            eligible_top: ti.map(|x| x.eligible_top).unwrap_or(false),
        });
    }

    let reg = compute_regular_honors_pure(&cands);
    let (split_en, split_cn) = comp_split_type(ctx, c.s);
    let year = comp_year_i32(ctx, c.s);
    let reg_end_day = s_mids[..45]
        .iter()
        .map(|&m| match_date(ctx, m))
        .filter_map(|d| (d.len() >= 10 && !d.starts_with("2099")).then(|| d[..10].to_string()))
        .max()
        .unwrap_or_else(|| format!("{}-04-15", year));

    // 3) 写入原生 `S.all_pro` + 去重同步 `Athlete.career_awards`
    if !reg.all_pro.is_empty() {
        let ap_json = build_all_pro_selection_json(&reg_end_day, &reg.all_pro);
        rec_set_json(ctx, RecordKindV1::LeagueCompetition, c.s, "all_pro", &ap_json);
        if let Some(s_lid) = league_id_by_name(ctx, "TACC") {
            for p in &reg.all_pro {
                let cat = match p.tier {
                    1 => "AllProFirst",
                    2 => "AllProSecond",
                    _ => "AllProThird",
                };
                let _ = push_athlete_league_award(
                    ctx,
                    p.aid,
                    year,
                    s_lid,
                    split_en,
                    c.s,
                    cat,
                    p.score,
                );
            }
        }
    }

    // 4) 缓存最佳新秀候选信息到存档键（供季后赛结束后合并进当季完整荣誉事件）
    let veterans: HashSet<usize> = save_id_list(ctx, VETERAN_AIDS_KEY)
        .unwrap_or_default()
        .into_iter()
        .collect();
    let rookie = cands
        .iter()
        .filter(|p| p.stat.matches >= REG_MIN_MATCHES.min(6))
        .filter(|p| p.age <= 19 || !veterans.contains(&p.aid))
        .max_by(|a, b| {
            let sa = (a.stat.avg_rating() * 100.0 + a.stat.win_rate_pct()) * a.tier_mult;
            let sb = (b.stat.avg_rating() * 100.0 + b.stat.win_rate_pct()) * b.tier_mult;
            sa.total_cmp(&sb).then(b.aid.cmp(&a.aid))
        });
    if let Some(rk) = rookie {
        let rk_stat = format!(
            "{}岁 · {} · 均分 {:.2} · 胜率 {:.0}%",
            rk.age,
            LANE_NAMES_CN[rk.lane],
            rk.stat.avg_rating(),
            rk.stat.win_rate_pct()
        );
        ctx.save_set_string(
            &format!("honors_rookie_{}", tag),
            &format!("{}\t{}\t{}\t{}", rk.name, rk.tid, rk.team_name, rk_stat),
        );
    }
    // 将本季出场达标的选手记入老将库（下一季起不再凭“首秀”拿新秀，仅 <=19 岁可争）
    let mut new_vets = veterans;
    for p in &cands {
        if p.stat.matches >= REG_MIN_MATCHES {
            new_vets.insert(p.aid);
        }
    }
    if !new_vets.is_empty() {
        let mut sorted: Vec<usize> = new_vets.into_iter().collect();
        sorted.sort_unstable();
        let csv = sorted
            .iter()
            .map(usize::to_string)
            .collect::<Vec<_>>()
            .join(",");
        ctx.save_set_string(VETERAN_AIDS_KEY, &csv);
    }

    // 5) 写入当季荣誉事件的常规赛部分（阶段 stage = "reg"，季后赛完结后补齐冠军/FMVP/季后赛MVP/黑马/主教练）
    let ev_id = format!("split:{}:{}:{}", year, split_en, tag);
    let mut ev = load_honor_event(ctx, &ev_id).unwrap_or_else(|| HonorEvent {
        id: ev_id.clone(),
        kind: "split".into(),
        year,
        title: format!("{} KPL {}", year, split_cn),
        stage: "reg".into(),
        ..HonorEvent::default()
    });
    if let Some(m1) = reg.mvp_top3.first() {
        ev.reg_mvp_name = m1.name.clone();
        ev.reg_mvp_tid = m1.tid;
        ev.reg_mvp_team = m1.team_name.clone();
        ev.reg_mvp_lane = m1.lane;
        ev.reg_mvp_champ = m1.champ.clone();
        ev.reg_mvp_stat = format!(
            "[{}] 均分 {:.2} · 小局MVP {}次 · 胜率 {}% · 综合分 {}",
            m1.tier_tag,
            m1.avg_rating_x100 as f64 / 100.0,
            m1.mvp_count,
            m1.win_rate_pct,
            m1.score
        );
        ev.reg_mvp_top3 = reg
            .mvp_top3
            .iter()
            .enumerate()
            .map(|(i, m)| format!("#{} {}({} · {}分)", i + 1, m.name, m.team_name, m.score))
            .collect::<Vec<_>>()
            .join("  |  ");
    }
    ev.lane_kings = reg
        .lane_kings
        .iter()
        .map(|lk| {
            (
                lk.lane,
                lk.name.clone(),
                lk.tid,
                lk.team_name.clone(),
                lk.tier_tag.clone(),
                lk.champ.clone(),
                lk.summary.clone(),
            )
        })
        .collect();
    ev.all_pro = reg
        .all_pro
        .iter()
        .map(|ap| {
            (
                ap.tier,
                ap.lane,
                ap.name.clone(),
                ap.tid,
                ap.team_name.clone(),
                ap.tier_tag.clone(),
                ap.score,
                ap.avg_rating_x100,
                ap.win_rate_pct,
            )
        })
        .collect();
    upsert_honor_event(ctx, &ev);

    // 6) 推送「KPL 常规赛荣誉榜」官宣新闻
    let mut body = format!(
        "{} KPL {} 常规赛荣誉正式揭晓（全 18 队三轮含卡位赛加权统计，S×1.15 / A×1.00 / B×0.85）：\n\n",
        year, split_cn
    );
    if !ev.reg_mvp_name.is_empty() {
        body.push_str(&format!(
            "★ KPL 常规赛 MVP：{}（{} · {}）\n   {}\n   Top3 候选：{}\n\n",
            ev.reg_mvp_name,
            ev.reg_mvp_team,
            LANE_NAMES_CN[ev.reg_mvp_lane],
            ev.reg_mvp_stat,
            ev.reg_mvp_top3
        ));
    }
    if !ev.lane_kings.is_empty() {
        body.push_str("★ KPL 五大分路王：\n");
        for (lane, name, _, tname, tag_g, champ, sum) in &ev.lane_kings {
            let ch_s = if champ.is_empty() {
                String::new()
            } else {
                format!(" · 招牌 {}", champ)
            };
            body.push_str(&format!(
                "  · {}：{}（{} [{}]{}）— {}\n",
                LANE_KING_TITLES[*lane], name, tname, tag_g, ch_s, sum
            ));
        }
        body.push('\n');
    }
    for (tier, title) in [(1u8, "最佳一阵"), (2, "最佳二阵"), (3, "最佳三阵")] {
        let line: Vec<String> = ev
            .all_pro
            .iter()
            .filter(|x| x.0 == tier)
            .map(|x| format!("{}:{}({})", LANE_NAMES_CN[x.1], x.2, x.4))
            .collect();
        if !line.is_empty() {
            body.push_str(&format!("★ KPL {}：{}\n", title, line.join(" / ")));
        }
    }
    body.push_str("\n完整荣誉榜单与历届荣耀墙：底部栏「综合赛制 → 荣誉殿堂」。");
    for tid in all_real_kpl_team_ids(ctx) {
        ctx.news_push(tid, &format!("{} KPL {} 常规赛荣誉公布", year, split_cn), &body, "KPL");
    }

    ctx.save_set_string(&done_key, "1");
    lock_played().all_pro_guarded_sig = None;
}

/// 季后赛 15 场完赛后，补齐当季完整 KPL 荣誉（总决赛 FMVP + 招牌英雄、全 15 场季后赛 MVP、
/// 最佳新秀、最佳突破战队、最佳主教练）并拉起「KPL 赛季颁奖盛典」待看标记。
pub(crate) fn maybe_finalize_split_honors(ctx: &mut StableServerCtx<'_>) {
    let Some(c) = sab_comps(ctx).or_else(|| sab_comps_all(ctx)) else {
        return;
    };
    let (Some(s_mids), Some(a_mids), Some(b_mids)) = (
        comp_mids(ctx, c.s),
        comp_mids(ctx, c.a),
        comp_mids(ctx, c.b),
    ) else {
        return;
    };
    if s_mids.len() < 45 {
        return;
    }
    let tag = s_mids[0];
    let done_key = format!("honors_split_done_{}", tag);
    if ctx.save_get_string(&done_key).is_some() {
        return;
    }
    let (Some(s_po), Some(a_po)) = (
        save_id_list(ctx, &format!("po_sids_{}", tag)),
        save_id_list(ctx, &format!("po_aids_{}", tag)),
    ) else {
        return;
    };
    if s_po.len() < 8 || a_po.len() < 8 {
        return;
    }
    let mut po_mids = Vec::with_capacity(16);
    for k in 0..8 {
        po_mids.push(s_po[k]);
        po_mids.push(a_po[k]);
    }
    if !playoff_all_played(ctx, &po_mids) {
        return;
    }
    let Some(ranking) = final_ranking(ctx, &po_mids) else {
        return;
    };
    let champ_tid = ranking[0];
    let runner_tid = ranking[1];
    let (_, sc1, sc2) = match_result(ctx, po_mids[14]).unwrap_or((champ_tid, 4, 0));
    let final_score = format!("{}:{}", sc1.max(sc2), sc1.min(sc2));
    let (split_en, split_cn) = comp_split_type(ctx, c.s);
    let year = comp_year_i32(ctx, c.s);
    let ev_id = format!("split:{}:{}:{}", year, split_en, tag);

    // 1) 通扫全部 15 场季后赛 MatchReplay → 季后赛 MVP；单扫总决赛 → FMVP + 招牌英雄
    let active_po = &po_mids[..15];
    let po_perfs = aggregate_match_replays(ctx, active_po);
    let fin_perfs = aggregate_match_replays(ctx, &[po_mids[14]]);

    let mut ev = load_honor_event(ctx, &ev_id).unwrap_or_else(|| HonorEvent {
        id: ev_id.clone(),
        kind: "split".into(),
        year,
        title: format!("{} KPL {}", year, split_cn),
        stage: "final".into(),
        ..HonorEvent::default()
    });
    ev.stage = "final".into();
    ev.champ_tid = champ_tid;
    ev.champ_name = team_name(ctx, champ_tid);
    ev.runner_tid = runner_tid;
    ev.runner_name = team_name(ctx, runner_tid);
    ev.final_score = final_score;

    if let Some(fmvp) = pick_replay_mvp(&fin_perfs, Some(champ_tid))
        .or_else(|| pick_replay_mvp(&po_perfs, Some(champ_tid)))
    {
        ev.fmvp_name = athlete_display_name(ctx, fmvp.aid);
        ev.fmvp_tid = fmvp.tid;
        ev.fmvp_team = team_name(ctx, fmvp.tid);
        ev.fmvp_lane = fmvp.lane;
        ev.fmvp_champ = fmvp.signature_champion();
        ev.fmvp_stat = format!(
            "均分 {:.2} · KDA {} · 局内MVP {}次",
            fmvp.avg_rating(),
            fmvp.kda_str(),
            fmvp.mvp_sets
        );
        if let Some(s_lid) = league_id_by_name(ctx, "TACC") {
            let _ = push_athlete_league_award(
                ctx,
                fmvp.aid,
                year,
                s_lid,
                split_en,
                c.s,
                "FinalsMvp",
                (fmvp.avg_rating() * 100.0).round() as i64,
            );
        }
    }

    if let Some(pmvp) = pick_replay_mvp(&po_perfs, None) {
        ev.po_mvp_name = athlete_display_name(ctx, pmvp.aid);
        ev.po_mvp_tid = pmvp.tid;
        ev.po_mvp_team = team_name(ctx, pmvp.tid);
        ev.po_mvp_champ = pmvp.signature_champion();
        ev.po_mvp_stat = format!(
            "全季后赛 {} 局 · 均分 {:.2} · KDA {} · MVP {}次",
            pmvp.sets,
            pmvp.avg_rating(),
            pmvp.kda_str(),
            pmvp.mvp_sets
        );
        if let Some(s_lid) = league_id_by_name(ctx, "TACC") {
            let _ = push_athlete_league_award(
                ctx,
                pmvp.aid,
                year,
                s_lid,
                split_en,
                c.s,
                "PlayoffMvp",
                (pmvp.avg_rating() * 100.0).round() as i64,
            );
        }
    }

    // 2) 最佳新秀（从常规赛阶段快照读取）
    if let Some(rk_raw) = ctx.save_get_string(&format!("honors_rookie_{}", tag)) {
        let f: Vec<&str> = rk_raw.split('\t').collect();
        if f.len() >= 4 {
            ev.rookie_name = f[0].to_string();
            ev.rookie_tid = f[1].parse().unwrap_or(usize::MAX);
            ev.rookie_team = f[2].to_string();
            ev.rookie_stat = f[3].to_string();
        }
    }

    // 3) 最佳突破战队（黑马奖）：比较 R2/R3 常规赛起点 vs 季后赛最终排名，选逆袭幅度最大者
    let fillers: HashSet<usize> = filler_ids(ctx).into_iter().collect();
    let tiers = build_team_tier_infos(
        ctx,
        c,
        tag,
        a_mids.first().copied().unwrap_or(0),
        b_mids.first().copied().unwrap_or(0),
        &fillers,
    );
    let mut best_dh: Option<(usize, i64, String)> = None;
    for (idx, &tid) in ranking.iter().enumerate() {
        let final_r = (idx + 1) as i64;
        let Some(ti) = tiers.get(&tid) else { continue };
        let start_r = match ti.r2_group {
            "B" => 15i64,
            "A" => 10i64,
            _ => ti.seed_rank as i64,
        };
        let r3_start = ti.seed_rank as i64;
        let jump = (start_r - final_r).max(r3_start - final_r);
        let bonus = if ti.r2_group == "B" && final_r <= 8 {
            4
        } else if ti.r3_group == "A" && final_r <= 4 {
            3
        } else {
            0
        };
        let score = jump * 10 + bonus * 5 + (11 - final_r);
        let note = format!(
            "{}组起步 → 常规赛第{} → 季后赛第{}名",
            ti.r2_group, ti.seed_rank, final_r
        );
        if best_dh.as_ref().map_or(true, |(_, bs, _)| score > *bs) {
            best_dh = Some((tid, score, note));
        }
    }
    if let Some((dh_tid, _, dh_note)) = best_dh {
        ev.darkhorse_tid = dh_tid;
        ev.darkhorse_team = team_name(ctx, dh_tid);
        ev.darkhorse_note = dh_note;
    }

    // 4) 最佳主教练（Team.manager_name：名次分 + 黑马逆袭加分，玩家队伍获奖专属标识）
    let player_tid = ctx.player_team_id(0);
    let mut best_coach: Option<(usize, i64, String, String)> = None;
    for (idx, &tid) in ranking.iter().enumerate() {
        let final_r = (idx + 1) as i64;
        let mgr = ctx
            .team_get_string(tid, "manager_name")
            .unwrap_or_else(|| format!("{} 主教练", team_name(ctx, tid)));
        let ti = tiers.get(&tid);
        let upset = ti
            .map(|x| (x.seed_rank as i64 - final_r).max(0))
            .unwrap_or(0);
        // 冠军基础分最高，但 A 组黑马杀进决赛/夺冠有额外执教加成
        let sc = (12 - final_r) * 20 + upset * 12;
        let note = format!(
            "执教 {} 夺得季后赛第 {} 名{}",
            team_name(ctx, tid),
            final_r,
            if upset >= 3 {
                format!("（逆袭上升 {} 位）", upset)
            } else {
                String::new()
            }
        );
        if best_coach.as_ref().map_or(true, |(_, bs, _, _)| sc > *bs) {
            best_coach = Some((tid, sc, mgr, note));
        }
    }
    if let Some((ctid, _, cname, cnote)) = best_coach {
        ev.coach_tid = ctid;
        ev.coach_name = cname;
        ev.coach_team = team_name(ctx, ctid);
        ev.coach_is_player = player_tid == Some(ctid);
        ev.coach_note = cnote;
    }
    if let Some(sn) = ctx.save_get_string(&format!("seat_summary_{}", tag)) {
        ev.seat_note = sn;
    }

    upsert_honor_event(ctx, &ev);

    // 推送赛季颁奖全名单新闻 & 触发「KPL 赛季颁奖盛典」动画待看
    let mut msg = format!(
        "{} KPL {} 赛季荣耀盛典获奖全名单：\n\n\
         🏆 总冠军：{}（{} 击败 {}）\n",
        year, split_cn, ev.champ_name, ev.final_score, ev.runner_name
    );
    if !ev.fmvp_name.is_empty() {
        let ch_s = if ev.fmvp_champ.is_empty() {
            String::new()
        } else {
            format!(" · 招牌英雄 {}", ev.fmvp_champ)
        };
        msg.push_str(&format!(
            "👑 总决赛 FMVP：{}（{}{}）— {}\n",
            ev.fmvp_name, ev.fmvp_team, ch_s, ev.fmvp_stat
        ));
    }
    if !ev.po_mvp_name.is_empty() {
        msg.push_str(&format!(
            "🔥 季后赛 MVP：{}（{}）— {}\n",
            ev.po_mvp_name, ev.po_mvp_team, ev.po_mvp_stat
        ));
    }
    if !ev.reg_mvp_name.is_empty() {
        msg.push_str(&format!(
            "⭐ 常规赛 MVP：{}（{}）— {}\n",
            ev.reg_mvp_name, ev.reg_mvp_team, ev.reg_mvp_stat
        ));
    }
    if !ev.rookie_name.is_empty() {
        msg.push_str(&format!(
            "🌱 最佳新秀：{}（{}）— {}\n",
            ev.rookie_name, ev.rookie_team, ev.rookie_stat
        ));
    }
    if !ev.darkhorse_team.is_empty() {
        msg.push_str(&format!(
            "🐎 最佳突破战队：{} — {}\n",
            ev.darkhorse_team, ev.darkhorse_note
        ));
    }
    if !ev.coach_name.is_empty() {
        msg.push_str(&format!(
            "📋 最佳主教练：{}（{}）— {}\n",
            ev.coach_name, ev.coach_team, ev.coach_note
        ));
    }
    msg.push_str("\n返回主界面可出席「KPL 赛季颁奖盛典」动画，或前往「综合赛制 → 荣誉殿堂」随时重播。");
    for tid in all_real_kpl_team_ids(ctx) {
        ctx.news_push(tid, &format!("{} KPL {} 赛季颁奖典礼", year, split_cn), &msg, "KPL");
    }
    queue_gala_if_unseen(ctx, &ev_id);
    ctx.save_set_string(&done_key, "1");
}

/// 检测已完结的国际杯（世界挑战者杯 `Masters` / 年度总决赛 `Champions`），记录冠军与 FMVP（含招牌英雄）。
/// 当年度总决赛 `Champions` 收官后，自动触发「KPL 年度荣耀盛典」。
pub(crate) fn maybe_record_cup_and_annual_honors(ctx: &mut StableServerCtx<'_>) {
    for tid in ctx.record_ids(RecordKindV1::Tournament) {
        let Some(tname) = ctx.record_get_string(RecordKindV1::Tournament, tid, "name") else {
            continue;
        };
        if tname != "Masters" && tname != "Champions" {
            continue;
        }
        let Some(cj) = ctx.record_get_json(RecordKindV1::Tournament, tid, "competitions") else {
            continue;
        };
        for cid in parse_ids(&cj) {
            let done_key = format!("honors_cup_done_{}", cid);
            if ctx.save_get_string(&done_key).is_some() {
                continue;
            }
            let Some(tm_j) =
                ctx.record_get_json(RecordKindV1::TournamentCompetition, cid, "tournament_matches")
            else {
                continue;
            };
            let mut tmids = parse_ids(&tm_j);
            if tmids.len() < 7 {
                continue;
            }
            let fin_flag = ctx
                .record_get_json(RecordKindV1::TournamentCompetition, cid, "finalized")
                .map(|s| s.trim() == "true")
                .unwrap_or(false);
            // 淘汰赛全部打完或已 finalized 才归档
            if !fin_flag && !tmids.iter().all(|&m| is_played(ctx, m)) {
                continue;
            }
            tmids.sort_by_key(|&m| (match_date(ctx, m), m));
            let Some(&final_mid) = tmids.last() else {
                continue;
            };
            let Some((champ_tid, sc1, sc2)) = match_result(ctx, final_mid) else {
                continue;
            };
            let Some(runner_tid) = po_loser_of(ctx, final_mid) else {
                continue;
            };
            let year: i32 = match_date(ctx, final_mid)
                .get(..4)
                .and_then(|s| s.parse().ok())
                .unwrap_or(2026);
            let cn_title = if tname == "Champions" {
                format!("{} KPL 年度总决赛", year)
            } else {
                format!("{} 世界挑战者杯", year)
            };
            let ev_id = format!("cup:{}:{}:{}", year, tname, cid);
            let fin_perfs = aggregate_match_replays(ctx, &[final_mid]);
            let ko_perfs = aggregate_match_replays(ctx, &tmids);
            let mut ev = HonorEvent {
                id: ev_id,
                kind: "cup".into(),
                year,
                title: cn_title,
                stage: "final".into(),
                champ_tid,
                champ_name: team_name(ctx, champ_tid),
                runner_tid,
                runner_name: team_name(ctx, runner_tid),
                final_score: format!("{}:{}", sc1.max(sc2), sc1.min(sc2)),
                ..HonorEvent::default()
            };
            if let Some(fmvp) = pick_replay_mvp(&fin_perfs, Some(champ_tid))
                .or_else(|| pick_replay_mvp(&ko_perfs, Some(champ_tid)))
            {
                ev.fmvp_name = athlete_display_name(ctx, fmvp.aid);
                ev.fmvp_tid = fmvp.tid;
                ev.fmvp_team = team_name(ctx, fmvp.tid);
                ev.fmvp_lane = fmvp.lane;
                ev.fmvp_champ = fmvp.signature_champion();
                ev.fmvp_stat = format!(
                    "均分 {:.2} · KDA {} · 局内MVP {}次",
                    fmvp.avg_rating(),
                    fmvp.kda_str(),
                    fmvp.mvp_sets
                );
            }
            upsert_honor_event(ctx, &ev);
            ctx.save_set_string(&done_key, "1");

            if tname == "Champions" {
                maybe_finalize_annual_honors(ctx, year, &ev);
            }
        }
    }
}

/// 年总 `Champions` 收官后自动汇总全年荣誉，评选「KPL 年度荣耀盛典」（年度最佳选手、
/// 年度最佳阵容、年度最佳俱乐部、年度最佳新秀）并触发年度盛典动画待看。
pub(crate) fn maybe_finalize_annual_honors(
    ctx: &mut StableServerCtx<'_>,
    year: i32,
    champions_ev: &HonorEvent,
) {
    let done_key = format!("honors_annual_done_{}", year);
    if ctx.save_get_string(&done_key).is_some() {
        return;
    }
    let board = ctx.save_get_string(HONOR_BOARD_KEY).unwrap_or_default();
    let all_evs = HonorEvent::parse_all(&board);
    let year_evs: Vec<&HonorEvent> = all_evs.iter().filter(|e| e.year == year).collect();

    // 1) 年度最佳俱乐部：综合春/夏冠军、世挑杯、年总冠军积分
    let mut club_pts: HashMap<usize, (i64, String, Vec<String>)> = HashMap::new();
    let mut add_club = |tid: usize, name: &str, pts: i64, tag_s: &str| {
        if tid == usize::MAX || name.is_empty() {
            return;
        }
        let e = club_pts
            .entry(tid)
            .or_insert_with(|| (0, name.to_string(), Vec::new()));
        e.0 += pts;
        e.2.push(tag_s.to_string());
    };
    for e in &year_evs {
        if e.kind == "split" && e.stage == "final" {
            add_club(e.champ_tid, &e.champ_name, 40, &format!("{}冠军", e.title));
            add_club(e.runner_tid, &e.runner_name, 20, &format!("{}亚军", e.title));
        } else if e.kind == "cup" {
            let is_champ = e.id.contains(":Champions:");
            let (w_p, r_p) = if is_champ { (60, 30) } else { (45, 22) };
            add_club(e.champ_tid, &e.champ_name, w_p, &format!("{}冠军", e.title));
            add_club(e.runner_tid, &e.runner_name, r_p, &format!("{}亚军", e.title));
        }
    }
    let best_club = club_pts
        .iter()
        .max_by(|a, b| a.1 .0.cmp(&b.1 .0).then(b.0.cmp(a.0)))
        .map(|(&tid, (pts, name, tags))| (tid, name.clone(), *pts, tags.join(" · ")));

    // 2) 年度最佳选手（Player of the Year）：累计全年 FMVP / 季后赛MVP / 常规赛MVP / 分路王 / 最佳一阵积分
    let mut player_pts: HashMap<String, (i64, usize, String, usize, String, Vec<String>)> =
        HashMap::new();
    let mut add_p = |name: &str, tid: usize, tname: &str, lane: usize, champ: &str, pts: i64, badge: &str| {
        if name.is_empty() {
            return;
        }
        let e = player_pts.entry(name.to_string()).or_insert_with(|| {
            (0, tid, tname.to_string(), lane, champ.to_string(), Vec::new())
        });
        e.0 += pts;
        if e.4.is_empty() && !champ.is_empty() {
            e.4 = champ.to_string();
        }
        e.5.push(badge.to_string());
    };
    for e in &year_evs {
        if e.kind == "cup" && e.id.contains(":Champions:") {
            add_p(&e.fmvp_name, e.fmvp_tid, &e.fmvp_team, e.fmvp_lane, &e.fmvp_champ, 80, "年总FMVP");
        } else if e.kind == "cup" {
            add_p(&e.fmvp_name, e.fmvp_tid, &e.fmvp_team, e.fmvp_lane, &e.fmvp_champ, 55, "世挑杯FMVP");
        } else if e.kind == "split" {
            add_p(&e.fmvp_name, e.fmvp_tid, &e.fmvp_team, e.fmvp_lane, &e.fmvp_champ, 50, "总决赛FMVP");
            add_p(&e.po_mvp_name, e.po_mvp_tid, &e.po_mvp_team, 0, &e.po_mvp_champ, 35, "季后赛MVP");
            add_p(&e.reg_mvp_name, e.reg_mvp_tid, &e.reg_mvp_team, e.reg_mvp_lane, &e.reg_mvp_champ, 40, "常规赛MVP");
            for (lane, n, tid, tn, _, ch, _) in &e.lane_kings {
                add_p(n, *tid, tn, *lane, ch, 18, LANE_KING_TITLES[*lane]);
            }
            for (tier, lane, n, tid, tn, _, _, _, _) in &e.all_pro {
                let p = match tier {
                    1 => 20,
                    2 => 10,
                    _ => 5,
                };
                add_p(n, *tid, tn, *lane, "", p, if *tier == 1 { "最佳一阵" } else { "最佳阵容" });
            }
        }
    }
    let poty = player_pts
        .iter()
        .max_by(|a, b| a.1 .0.cmp(&b.1 .0).then(b.0.cmp(a.0)))
        .map(|(n, v)| (n.clone(), v.1, v.2.clone(), v.3, v.4.clone(), v.0, v.5.join(" · ")));

    // 3) 年度最佳阵容（全年 5 路一阵：汇总春/夏最佳阵容得分最高者）
    let mut lane_agg: [HashMap<String, (i64, usize, String, String, i64, i64, i64)>; 5] =
        Default::default();
    for e in year_evs.iter().filter(|e| e.kind == "split") {
        for (tier, lane, n, tid, tn, tg, sc, avg, wr) in &e.all_pro {
            if *lane >= 5 {
                continue;
            }
            let bonus = match tier {
                1 => 150,
                2 => 80,
                _ => 30,
            };
            let en = lane_agg[*lane]
                .entry(n.clone())
                .or_insert((0, *tid, tn.clone(), tg.clone(), 0, 0, 0));
            en.0 += sc + bonus;
            en.4 += avg;
            en.5 += wr;
            en.6 += 1;
        }
    }
    let mut annual_ap = Vec::new();
    for lane in 0..5 {
        if let Some((n, (tot_sc, tid, tn, tg, avg_s, wr_s, cnt))) = lane_agg[lane]
            .iter()
            .max_by(|a, b| a.1 .0.cmp(&b.1 .0).then(b.0.cmp(a.0)))
        {
            let c = (*cnt).max(1);
            annual_ap.push((
                1u8,
                lane,
                n.clone(),
                *tid,
                tn.clone(),
                tg.clone(),
                *tot_sc,
                avg_s / c,
                wr_s / c,
            ));
        }
    }

    // 4) 年度最佳新秀：优先夏季赛最佳新秀，否则春季赛最佳新秀
    let ann_rookie = year_evs
        .iter()
        .rev()
        .find(|e| e.kind == "split" && !e.rookie_name.is_empty())
        .map(|e| (e.rookie_name.clone(), e.rookie_tid, e.rookie_team.clone(), e.rookie_stat.clone()));

    let ev_id = format!("annual:{}", year);
    let mut aev = HonorEvent {
        id: ev_id.clone(),
        kind: "annual".into(),
        year,
        title: format!("{} KPL 年度荣耀盛典", year),
        stage: "final".into(),
        champ_tid: champions_ev.champ_tid,
        champ_name: champions_ev.champ_name.clone(),
        runner_tid: champions_ev.runner_tid,
        runner_name: champions_ev.runner_name.clone(),
        final_score: champions_ev.final_score.clone(),
        fmvp_name: champions_ev.fmvp_name.clone(),
        fmvp_tid: champions_ev.fmvp_tid,
        fmvp_team: champions_ev.fmvp_team.clone(),
        fmvp_lane: champions_ev.fmvp_lane,
        fmvp_champ: champions_ev.fmvp_champ.clone(),
        fmvp_stat: champions_ev.fmvp_stat.clone(),
        all_pro: annual_ap,
        ..HonorEvent::default()
    };
    if let Some((n, tid, tn, lane, ch, pts, badges)) = poty {
        aev.reg_mvp_name = n;
        aev.reg_mvp_tid = tid;
        aev.reg_mvp_team = tn;
        aev.reg_mvp_lane = lane;
        aev.reg_mvp_champ = ch;
        aev.reg_mvp_stat = format!("年度荣耀分 {} · {}", pts, badges);
    }
    if let Some((tid, name, pts, tags)) = best_club {
        aev.darkhorse_tid = tid;
        aev.darkhorse_team = name;
        aev.darkhorse_note = format!("年度俱乐部积分 {} · {}", pts, tags);
    }
    if let Some((rn, rtid, rt, rs)) = ann_rookie {
        aev.rookie_name = rn;
        aev.rookie_tid = rtid;
        aev.rookie_team = rt;
        aev.rookie_stat = rs;
    }

    upsert_honor_event(ctx, &aev);
    let msg = format!(
        "{} KPL 年度荣耀盛典正式揭晓：\n\n\
         👑 年度最佳选手：{}（{}）— {}\n\
         🏆 年度最佳俱乐部：{} — {}\n\
         🌟 年度总决赛冠军：{}（FMVP：{}）\n\
         🌱 年度最佳新秀：{}（{}）\n\n\
         返回主界面可出席「{} KPL 年度荣耀盛典」动画，或前往「综合赛制 → 荣誉殿堂」随时回顾。",
        year,
        aev.reg_mvp_name,
        aev.reg_mvp_team,
        aev.reg_mvp_stat,
        aev.darkhorse_team,
        aev.darkhorse_note,
        aev.champ_name,
        aev.fmvp_name,
        aev.rookie_name,
        aev.rookie_team,
        year
    );
    for tid in all_real_kpl_team_ids(ctx) {
        ctx.news_push(tid, &format!("{} KPL 年度荣耀盛典", year), &msg, "KPL");
    }
    queue_gala_if_unseen(ctx, &ev_id);
    ctx.save_set_string(&done_key, "1");
}

/// 旧档升级一次性历史荣誉回填：读档时扫描已经完赛的历史春/夏 KPL 与国际杯容器及既有回放，
/// 重建冠军、比分、FMVP（含招牌英雄）与季后赛 MVP，确保老存档打开「荣誉殿堂」立即可看可重播。
pub(crate) fn backfill_historical_honors_on_load(ctx: &mut StableServerCtx<'_>) {
    const BACKFILL_KEY: &str = "honors_backfill_v1";
    if ctx.save_get_string(BACKFILL_KEY).is_some() {
        publish_honor_board(ctx);
        return;
    }
    // 1) 回填历届已完赛的 KPL 春/夏季赛（不弹旧盛典邀请，不发重复新闻）
    for cid in sab_all_s_comps(ctx) {
        let Some(mids) = comp_mids(ctx, cid) else {
            continue;
        };
        let Some(&tag) = mids.first() else { continue };
        let done_key = format!("honors_split_done_{}", tag);
        if ctx.save_get_string(&done_key).is_some() {
            continue;
        }
        let (Some(s_po), Some(a_po)) = (
            save_id_list(ctx, &format!("po_sids_{}", tag)),
            save_id_list(ctx, &format!("po_aids_{}", tag)),
        ) else {
            continue;
        };
        if s_po.len() < 8 || a_po.len() < 8 {
            continue;
        }
        let mut po_mids = Vec::with_capacity(16);
        for k in 0..8 {
            po_mids.push(s_po[k]);
            po_mids.push(a_po[k]);
        }
        if !playoff_all_played(ctx, &po_mids) {
            continue;
        }
        let Some(ranking) = final_ranking(ctx, &po_mids) else {
            continue;
        };
        let champ_tid = ranking[0];
        let runner_tid = ranking[1];
        let (_, sc1, sc2) = match_result(ctx, po_mids[14]).unwrap_or((champ_tid, 4, 0));
        let (split_en, split_cn) = comp_split_type(ctx, cid);
        let year = comp_year_i32(ctx, cid);
        let ev_id = format!("split:{}:{}:{}", year, split_en, tag);
        let po_perfs = aggregate_match_replays(ctx, &po_mids[..15]);
        let fin_perfs = aggregate_match_replays(ctx, &[po_mids[14]]);
        let mut ev = HonorEvent {
            id: ev_id.clone(),
            kind: "split".into(),
            year,
            title: format!("{} KPL {}", year, split_cn),
            stage: "final".into(),
            champ_tid,
            champ_name: team_name(ctx, champ_tid),
            runner_tid,
            runner_name: team_name(ctx, runner_tid),
            final_score: format!("{}:{}", sc1.max(sc2), sc1.min(sc2)),
            ..HonorEvent::default()
        };
        if let Some(fmvp) = pick_replay_mvp(&fin_perfs, Some(champ_tid))
            .or_else(|| pick_replay_mvp(&po_perfs, Some(champ_tid)))
        {
            ev.fmvp_name = athlete_display_name(ctx, fmvp.aid);
            ev.fmvp_tid = fmvp.tid;
            ev.fmvp_team = team_name(ctx, fmvp.tid);
            ev.fmvp_lane = fmvp.lane;
            ev.fmvp_champ = fmvp.signature_champion();
            ev.fmvp_stat = format!(
                "均分 {:.2} · KDA {} · MVP {}次",
                fmvp.avg_rating(),
                fmvp.kda_str(),
                fmvp.mvp_sets
            );
            if let Some(s_lid) = league_id_by_name(ctx, "TACC") {
                let _ = push_athlete_league_award(
                    ctx,
                    fmvp.aid,
                    year,
                    s_lid,
                    split_en,
                    cid,
                    "FinalsMvp",
                    (fmvp.avg_rating() * 100.0).round() as i64,
                );
            }
        }
        if let Some(pmvp) = pick_replay_mvp(&po_perfs, None) {
            ev.po_mvp_name = athlete_display_name(ctx, pmvp.aid);
            ev.po_mvp_tid = pmvp.tid;
            ev.po_mvp_team = team_name(ctx, pmvp.tid);
            ev.po_mvp_champ = pmvp.signature_champion();
            ev.po_mvp_stat = format!(
                "全季后赛 {} 局 · 均分 {:.2} · KDA {}",
                pmvp.sets,
                pmvp.avg_rating(),
                pmvp.kda_str()
            );
        }
        upsert_honor_event(ctx, &ev);
        // 标记历史届次为已归档且已看过盛典，不打扰老档玩家（荣誉殿堂仍可随时重播！）
        ctx.save_set_string(&done_key, "backfill");
        mark_gala_seen(ctx, &ev_id);
    }
    // 2) 回填历届已完结国际杯
    maybe_record_cup_and_annual_honors(ctx);
    // 老档回填出来的年度盛典也不强弹邀请，仅保留在荣誉殿堂供玩家随时点击重播
    if let Some(pending) = ctx.save_get_string(GALA_PENDING_KEY) {
        mark_gala_seen(ctx, &pending);
    }
    ctx.save_set_string(BACKFILL_KEY, "1");
    publish_honor_board(ctx);
}

/// 席位赛结算后把升降级摘要挂回对应赛季的荣誉归档事件，并刷新客户端荣誉墙。
pub(crate) fn attach_seat_note_to_honor(ctx: &mut StableServerCtx<'_>, tag: usize, note: &str) {
    ctx.save_set_string(&format!("seat_summary_{}", tag), note);
    let suffix = format!(":{}", tag);
    let ids: Vec<String> = ctx
        .save_get_string(HONOR_INDEX_KEY)
        .map(|s| s.lines().map(|l| l.trim().to_string()).collect())
        .unwrap_or_default();
    for id in ids {
        if id.starts_with("split:") && id.ends_with(&suffix) {
            if let Some(mut ev) = load_honor_event(ctx, &id) {
                if ev.seat_note != note {
                    ev.seat_note = note.to_string();
                    upsert_honor_event(ctx, &ev);
                }
            }
        }
    }
}

/// 统一事件驱动入口（挂在 `on_server_start` 与 `after_management_tick` 的 `cup_may_have_moved` 内）：
/// 常规赛收官合流 + 最佳阵容/分路王/MVP → 季后赛收官完整荣誉 → 国际杯与年度荣耀盛典。
pub(crate) fn maybe_run_kpl_honors(ctx: &mut StableServerCtx<'_>) {
    maybe_merge_stats_and_regular_honors(ctx);
    maybe_finalize_split_honors(ctx);
    maybe_record_cup_and_annual_honors(ctx);
}
