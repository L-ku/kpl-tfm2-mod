use crate::*;

/// 单机 BP 禁用英雄数模式存档键：缺省 / `"split5"` = KPL 3+2 两阶段 5Ban（默认自动开启）；`"off"` = 原版默认 3Ban。
pub(crate) const BAN5_MODE_KEY: &str = "kpl_ban5_mode";
/// 0 = KPL 5Ban(3+2 分段)，1 = 原版默认（0/false）。进档与点击切换时刷新，供每 tick 零 FFI 对齐。
pub(crate) static BAN5_TARGET_MODE: AtomicU8 = AtomicU8::new(0);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Ban5WorldLayout {
    pub(crate) off_state_world: usize,
    pub(crate) off_deathmatch_time: usize,
    pub(crate) off_ban_count: usize,
    pub(crate) off_two_phase_ban: usize,
    pub(crate) off_banpick_style: usize,
}

pub(crate) static BAN5_LAYOUT: OnceLock<Option<Ban5WorldLayout>> = OnceLock::new();

#[cfg(target_os = "windows")]
extern "system" {
    fn GetModuleHandleW(lp_module_name: *const u16) -> usize;
}

/// 从 `ServerVtableV1::save_version` 前 96 字节指令流动态提取 `ServerHookState -> World*` 偏移：
/// 同时校验该函数确实读取了 `[rcx]`（mod_id ptr）与 `[rcx + 8]`（mod_id len），杜绝结构漂移误判。
pub(crate) fn parse_save_version_world_offset(code: &[u8]) -> Option<usize> {
    let slice = &code[..code.len().min(96)];
    if slice.len() < 4 {
        return None;
    }
    let mut world_off: Option<usize> = None;
    let mut saw_ptr0 = false;
    let mut saw_len8 = false;
    for i in 0..=slice.len() - 4 {
        let b0 = slice[i];
        let b1 = slice[i + 1];
        let b2 = slice[i + 2];
        if (b0 == 0x48 || b0 == 0x4C) && b1 == 0x8B {
            // `mov reg, qword ptr [rcx]` => mod=00, rm=001
            if (b2 & 0xC7) == 0x01 {
                saw_ptr0 = true;
            }
            // `mov reg, qword ptr [rcx + disp8]` => mod=01, rm=001
            if (b2 & 0xC7) == 0x41 {
                let disp = slice[i + 3] as usize;
                if disp == 0x08 {
                    saw_len8 = true;
                } else if (0x10..=0x40).contains(&disp) && disp % 8 == 0 && world_off.is_none() {
                    world_off = Some(disp);
                }
            }
        }
    }
    if saw_ptr0 && saw_len8 {
        world_off
    } else {
        None
    }
}

/// 从宿主 `.text` / `.rdata` 中的 `GamePlayOption` JSON 反射函数动态提取四个核心字段偏移：
/// `(off_deathmatch_time, off_ban_count, off_two_phase_ban, off_banpick_style)`。
///
/// 之所以采用反射签名动态解析而非硬编码偏移：即使后续小版本增删 `GamePlayOption` 字段导致偏移平移，
/// 也能从宿主自身的字段名反射表自动对齐新偏移；一旦未来结构彻底重写不匹配，则安全返回 `None` 零崩溃降级。
pub(crate) fn parse_gpo_reflection_offsets(
    text: &[u8],
    text_rva: usize,
    rdata: &[u8],
    rdata_rva: usize,
) -> Option<(usize, usize, usize, usize)> {
    const ANCHOR: &[u8] = b"room_practice_ban_count";
    let find_field_in_window = |win: &[u8], win_base_rva: usize, name: &[u8]| -> Option<usize> {
        let nlen = name.len() as u32;
        let len_bytes = nlen.to_le_bytes();
        let mut idx = 0usize;
        while idx + 19 <= win.len() {
            if win[idx] == 0x48 && win[idx + 1] == 0x8D && win[idx + 2] == 0x15 {
                let rel = i32::from_le_bytes([
                    win[idx + 3],
                    win[idx + 4],
                    win[idx + 5],
                    win[idx + 6],
                ]) as i64;
                let rip_next = (win_base_rva + idx + 7) as i64;
                let target = rip_next + rel;
                if target >= rdata_rva as i64 {
                    let roff = (target as usize) - rdata_rva;
                    if roff.saturating_add(name.len()) <= rdata.len()
                        && &rdata[roff..roff + name.len()] == name
                    {
                        let tail_end = (idx + 19).min(win.len());
                        let tail = &win[idx + 7..tail_end];
                        let has_len = tail.windows(6).any(|w| {
                            w[0] == 0x41
                                && w[1] == 0xB8
                                && w[2..6] == len_bytes
                        });
                        if has_len {
                            for back in 7..=24 {
                                if idx < back {
                                    break;
                                }
                                let p = idx - back;
                                let b0 = win[p];
                                let b1 = win[p + 1];
                                let b2 = win[p + 2];
                                if (b0 == 0x48 || b0 == 0x4C)
                                    && b1 == 0x8D
                                    && (b2 & 0xC0) == 0x80
                                    && (b2 & 0x07) != 0x04
                                {
                                    let disp = u32::from_le_bytes([
                                        win[p + 3],
                                        win[p + 4],
                                        win[p + 5],
                                        win[p + 6],
                                    ]) as usize;
                                    if (0x100..=0x4000).contains(&disp) {
                                        return Some(disp);
                                    }
                                }
                            }
                        }
                    }
                }
            }
            idx += 1;
        }
        None
    };

    let anchor_len_bytes = (ANCHOR.len() as u32).to_le_bytes();
    let mut pos = 0usize;
    while pos + 19 <= text.len() {
        if text[pos] == 0x48 && text[pos + 1] == 0x8D && text[pos + 2] == 0x15 {
            let rel = i32::from_le_bytes([
                text[pos + 3],
                text[pos + 4],
                text[pos + 5],
                text[pos + 6],
            ]) as i64;
            let target = ((text_rva + pos + 7) as i64) + rel;
            if target >= rdata_rva as i64 {
                let roff = (target as usize) - rdata_rva;
                if roff.saturating_add(ANCHOR.len()) <= rdata.len()
                    && &rdata[roff..roff + ANCHOR.len()] == ANCHOR
                {
                    let tail = &text[pos + 7..(pos + 19).min(text.len())];
                    let has_len = tail.windows(6).any(|w| {
                        w[0] == 0x41 && w[1] == 0xB8 && w[2..6] == anchor_len_bytes
                    });
                    if has_len {
                        let win_lo = pos.saturating_sub(0x500);
                        let win_hi = (pos + 0x100).min(text.len());
                        let win = &text[win_lo..win_hi];
                        let base_rva = text_rva + win_lo;
                        if let (Some(dm), Some(bc), Some(tp), Some(bs)) = (
                            find_field_in_window(win, base_rva, b"deathmatch_time_limit_sec"),
                            find_field_in_window(win, base_rva, b"room_practice_ban_count"),
                            find_field_in_window(win, base_rva, b"room_practice_two_phase_ban"),
                            find_field_in_window(win, base_rva, b"banpick_style"),
                        ) {
                            if dm % 8 == 0
                                && bc % 8 == 0
                                && dm != bc
                                && bc != tp
                                && tp != bs
                                && dm != tp
                                && dm != bs
                                && bc != bs
                            {
                                return Some((dm, bc, tp, bs));
                            }
                        }
                    }
                }
            }
        }
        pos += 1;
    }
    None
}

pub(crate) unsafe fn resolve_ban5_layout_uncached(
    vtable: *const mod_api_stable::ServerVtableV1,
) -> Option<Ban5WorldLayout> {
    #[cfg(not(target_os = "windows"))]
    {
        let _ = vtable;
        return None;
    }
    #[cfg(target_os = "windows")]
    {
        if vtable.is_null() {
            return None;
        }
        let save_ver_fn = (*vtable).save_version?;
        let code_addr = save_ver_fn as usize;
        let base = GetModuleHandleW(std::ptr::null());
        if base == 0 || code_addr <= base {
            return None;
        }
        if *(base as *const u16) != 0x5A4D {
            return None;
        }
        let e_lfanew = *((base + 0x3C) as *const u32) as usize;
        if !(0x40..=0x400).contains(&e_lfanew) {
            return None;
        }
        let pe = base + e_lfanew;
        if *(pe as *const u32) != 0x0000_4550 {
            return None;
        }
        let machine = *((pe + 0x04) as *const u16);
        let num_sec = *((pe + 0x06) as *const u16) as usize;
        let opt_size = *((pe + 0x14) as *const u16) as usize;
        if machine != 0x8664 || !(1..=64).contains(&num_sec) || !(0x70..=0x400).contains(&opt_size)
        {
            return None;
        }
        let opt = pe + 0x18;
        if *(opt as *const u16) != 0x020B {
            return None;
        }
        let size_of_image = *((opt + 0x38) as *const u32) as usize;
        let fn_rva = code_addr - base;
        if fn_rva.saturating_add(96) > size_of_image {
            return None;
        }
        let sec_table = opt + opt_size;
        let mut text_sec: Option<(&[u8], usize)> = None;
        let mut rdata_sec: Option<(&[u8], usize)> = None;
        for i in 0..num_sec {
            let sh = sec_table + i * 40;
            if (sh - base).saturating_add(40) > size_of_image {
                break;
            }
            let name = std::slice::from_raw_parts(sh as *const u8, 8);
            let vsize = *((sh + 8) as *const u32) as usize;
            let rva = *((sh + 12) as *const u32) as usize;
            if vsize == 0 || rva.saturating_add(vsize) > size_of_image {
                continue;
            }
            let slice = std::slice::from_raw_parts((base + rva) as *const u8, vsize);
            if name == b".text\0\0\0" {
                text_sec = Some((slice, rva));
            } else if name == b".rdata\0\0" {
                rdata_sec = Some((slice, rva));
            }
        }
        let (text, text_rva) = text_sec?;
        let (rdata, rdata_rva) = rdata_sec?;
        if fn_rva < text_rva || fn_rva.saturating_add(96) > text_rva + text.len() {
            return None;
        }
        let fn_off = fn_rva - text_rva;
        let off_state_world = parse_save_version_world_offset(&text[fn_off..fn_off + 96])?;
        let (off_deathmatch_time, off_ban_count, off_two_phase_ban, off_banpick_style) =
            parse_gpo_reflection_offsets(text, text_rva, rdata, rdata_rva)?;
        let layout = Ban5WorldLayout {
            off_state_world,
            off_deathmatch_time,
            off_ban_count,
            off_two_phase_ban,
            off_banpick_style,
        };
        po_log_file(&format!(
            "[ban5] resolved world layout: state_world=0x{:x} dm=0x{:x} ban_count=0x{:x} two_phase=0x{:x} bp_style=0x{:x}",
            layout.off_state_world,
            layout.off_deathmatch_time,
            layout.off_ban_count,
            layout.off_two_phase_ban,
            layout.off_banpick_style
        ));
        Some(layout)
    }
}

/// 三重校验把单机服务端 `World.game_play_option` 对齐为 KPL 两阶段 5Ban（`ban_count=5, two_phase_ban=true`）
/// 或玩家手动切回的原版默认（`0, false`）。绝不改动 `banpick_style`（全局 BP / 经典模式）。
pub(crate) fn sync_world_ban5_raw(ctx: &mut StableServerCtx<'_>, force_log: bool) -> bool {
    let raw = ctx.raw_ptr();
    if raw.is_null() {
        return false;
    }
    unsafe {
        if (*raw).size < std::mem::size_of::<mod_api_stable::ServerCtxV1>()
            || (*raw).vtable.is_null()
            || (*raw).state.is_null()
        {
            return false;
        }
        let layout = match BAN5_LAYOUT.get_or_init(|| resolve_ban5_layout_uncached((*raw).vtable)) {
            Some(l) => *l,
            None => {
                if force_log {
                    po_log_file("[ban5] layout signature unmatched — safe fallback without patch");
                }
                return false;
            }
        };
        let state_bytes = (*raw).state as *const u8;
        // 第一重锁：校验 `ServerHookState` 头部必须是本 Mod 自身的 `("kpl_sab", 7)` 切片。
        let mod_id_ptr = *(state_bytes as *const *const u8);
        let mod_id_len = *((state_bytes as *const usize).add(1));
        if mod_id_ptr.is_null()
            || mod_id_len != 7
            || std::slice::from_raw_parts(mod_id_ptr, 7) != b"kpl_sab"
        {
            if force_log {
                po_log_file("[ban5] ServerHookState mod_id check failed — aborting");
            }
            return false;
        }
        // 第二重锁：取出 `World*` 并验证指针对齐。
        let world = *(state_bytes.add(layout.off_state_world) as *const *mut u8);
        if world.is_null() || (world as usize) % 8 != 0 {
            return false;
        }
        // 第三重锁：校验 `World.game_play_option` 相邻实时字段不变量（死斗时限固定为 30/60/90/120，
        // `banpick_style` 为 0..=2，`ban_count` 为 0..=5，`two_phase_ban` 为 0..=1）。
        let dm_time = *(world.add(layout.off_deathmatch_time) as *const u64);
        let bp_style = *world.add(layout.off_banpick_style);
        let cur_ban = *(world.add(layout.off_ban_count) as *const u64);
        let cur_two = *world.add(layout.off_two_phase_ban);
        if !matches!(dm_time, 30 | 60 | 90 | 120)
            || bp_style > 2
            || cur_ban > 5
            || cur_two > 1
        {
            if force_log {
                po_log_file(&format!(
                    "[ban5] world invariant rejected: dm={dm_time} style={bp_style} ban={cur_ban} two={cur_two}"
                ));
            }
            return false;
        }
        let (want_ban, want_two) = if BAN5_TARGET_MODE.load(Ordering::Relaxed) == 1 {
            (0u64, 0u8)
        } else {
            (5u64, 1u8)
        };
        if cur_ban != want_ban || cur_two != want_two {
            *(world.add(layout.off_ban_count) as *mut u64) = want_ban;
            *world.add(layout.off_two_phase_ban) = want_two;
            po_log_file(&format!(
                "[ban5] synced singleplayer BP: ban_count {cur_ban}->{want_ban}, two_phase {cur_two}->{want_two} (banpick_style={bp_style} untouched)"
            ));
        } else if force_log {
            po_log_file(&format!(
                "[ban5] singleplayer BP already in sync: ban_count={cur_ban}, two_phase={cur_two} (banpick_style={bp_style})"
            ));
        }
        true
    }
}

/// 每次进服 / 读档（包括同进程切换存档）时读取当前存档的 5Ban 模式并立即同步到 `World`。
/// 新存档与既有老存档默认全部自动启用 `split5`（两阶段 3+2 分段 5Ban），无需任何设置菜单操作。
pub(crate) fn init_ban5_on_server_start(ctx: &mut StableServerCtx<'_>) {
    let is_off = match ctx.save_get_string(BAN5_MODE_KEY).as_deref() {
        Some("off") => true,
        Some("split5") => false,
        _ => {
            ctx.save_set_string(BAN5_MODE_KEY, "split5");
            false
        }
    };
    BAN5_TARGET_MODE.store(if is_off { 1 } else { 0 }, Ordering::Relaxed);
    let _ = sync_world_ban5_raw(ctx, true);
}
