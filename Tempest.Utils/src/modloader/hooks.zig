//! Win32 filesystem hooks for the Tempest V3 runtime modloader.
//!
//! Hooks:
//!   - `CreateFileW`, `CreateFileA`
//!   - `GetFileAttributesW`, `GetFileAttributesA`
//!   - `GetFileAttributesExW`, `GetFileAttributesExA`
//!   - `FindFirstFileW`, `FindFirstFileExW`, `FindFirstFileA`, `FindFirstFileExA`
//!   - `FindNextFileW`, `FindNextFileA`, `FindClose`
//!   - `LdrLoadDll`, which every `LoadLibrary` ends in and which opens files below kernel32
//!
//! Uses a thread-local recursion guard so nested kernel32 calls (e.g.
//! `CreateFileA` -> `CreateFileW` or `FindFirstFileW` -> `FindFirstFileExW`)
//! never double-hook or recurse.

const std = @import("std");
const windows = std.os.windows;
const detourz = @import("detourz");
const path_util = @import("path.zig");
const manifest_mod = @import("manifest.zig");
const dll_util = @import("dll.zig");

const BOOL = windows.BOOL;
const HANDLE = windows.HANDLE;
const DWORD = windows.DWORD;
const INVALID_HANDLE: HANDLE = @ptrFromInt(std.math.maxInt(usize));
const INVALID_FILE_ATTRIBUTES: DWORD = 0xFFFFFFFF;
const FILE_ATTRIBUTE_DIRECTORY: DWORD = 0x10;
const ERROR_FILE_NOT_FOUND: DWORD = 2;
const ERROR_NO_MORE_FILES: DWORD = 18;
const GENERIC_WRITE: DWORD = 0x40000000;
const FILE_WRITE_DATA: DWORD = 0x0002;
const FILE_APPEND_DATA: DWORD = 0x0004;
const MAX_PATH = 260;

const FILETIME = extern struct { low: u32, high: u32 };

const WIN32_FILE_ATTRIBUTE_DATA = extern struct {
    attributes: u32,
    creation_time: FILETIME,
    last_access_time: FILETIME,
    last_write_time: FILETIME,
    size_high: u32,
    size_low: u32,
};

const WIN32_FIND_DATAW = extern struct {
    attributes: u32,
    creation_time: FILETIME,
    last_access_time: FILETIME,
    last_write_time: FILETIME,
    size_high: u32,
    size_low: u32,
    reserved: [2]u32,
    name: [MAX_PATH]u16,
    short_name: [14]u16,
};

const WIN32_FIND_DATAA = extern struct {
    attributes: u32,
    creation_time: FILETIME,
    last_access_time: FILETIME,
    last_write_time: FILETIME,
    size_high: u32,
    size_low: u32,
    reserved: [2]u32,
    name: [MAX_PATH]u8,
    short_name: [14]u8,
};

extern "kernel32" fn GetModuleHandleW(name: ?[*:0]const u16) callconv(.winapi) ?*anyopaque;
extern "kernel32" fn GetModuleFileNameW(module: ?*anyopaque, buffer: [*]u16, size: u32) callconv(.winapi) u32;
extern "kernel32" fn GetProcAddress(module: *anyopaque, name: [*:0]const u8) callconv(.winapi) ?*anyopaque;
extern "kernel32" fn GetCurrentThread() callconv(.winapi) HANDLE;
extern "kernel32" fn GetLastError() callconv(.winapi) DWORD;
extern "kernel32" fn SetLastError(code: DWORD) callconv(.winapi) void;
extern "kernel32" fn GetFullPathNameW(name: [*:0]const u16, size: u32, buffer: [*]u16, file_part: ?*?[*]u16) callconv(.winapi) u32;
extern "kernel32" fn GetFullPathNameA(name: [*:0]const u8, size: u32, buffer: [*]u8, file_part: ?*?[*]u8) callconv(.winapi) u32;
extern "kernel32" fn MultiByteToWideChar(code_page: u32, flags: u32, src: [*]const u8, src_len: i32, dst: ?[*]u16, dst_len: i32) callconv(.winapi) i32;
extern "kernel32" fn WideCharToMultiByte(code_page: u32, flags: u32, src: [*]const u16, src_len: i32, dst: ?[*]u8, dst_len: i32, default_char: ?*const u8, used_default: ?*BOOL) callconv(.winapi) i32;

const CreateFileWFn = *const fn ([*:0]const u16, DWORD, DWORD, ?*anyopaque, DWORD, DWORD, ?HANDLE) callconv(.winapi) HANDLE;
const CreateFileAFn = *const fn ([*:0]const u8, DWORD, DWORD, ?*anyopaque, DWORD, DWORD, ?HANDLE) callconv(.winapi) HANDLE;
const GetFileAttributesWFn = *const fn ([*:0]const u16) callconv(.winapi) DWORD;
const GetFileAttributesAFn = *const fn ([*:0]const u8) callconv(.winapi) DWORD;
const GetFileAttributesExWFn = *const fn ([*:0]const u16, u32, *WIN32_FILE_ATTRIBUTE_DATA) callconv(.winapi) BOOL;
const GetFileAttributesExAFn = *const fn ([*:0]const u8, u32, *WIN32_FILE_ATTRIBUTE_DATA) callconv(.winapi) BOOL;
const FindFirstFileWFn = *const fn ([*:0]const u16, *WIN32_FIND_DATAW) callconv(.winapi) HANDLE;
const FindFirstFileExWFn = *const fn ([*:0]const u16, u32, *WIN32_FIND_DATAW, u32, ?*anyopaque, DWORD) callconv(.winapi) HANDLE;
const FindFirstFileAFn = *const fn ([*:0]const u8, *WIN32_FIND_DATAA) callconv(.winapi) HANDLE;
const FindFirstFileExAFn = *const fn ([*:0]const u8, u32, *WIN32_FIND_DATAA, u32, ?*anyopaque, DWORD) callconv(.winapi) HANDLE;
const FindNextFileWFn = *const fn (HANDLE, *WIN32_FIND_DATAW) callconv(.winapi) BOOL;
const FindNextFileAFn = *const fn (HANDLE, *WIN32_FIND_DATAA) callconv(.winapi) BOOL;
const UNICODE_STRING = extern struct { length: u16, maximum_length: u16, buffer: ?[*]const u16 };
const LdrLoadDllFn = *const fn (usize, ?*u32, *const UNICODE_STRING, *?*anyopaque) callconv(.winapi) i32;
const FindCloseFn = *const fn (HANDLE) callconv(.winapi) BOOL;

var orig_create_file_w: CreateFileWFn = undefined;
var orig_create_file_a: CreateFileAFn = undefined;
var orig_get_attr_w: GetFileAttributesWFn = undefined;
var orig_get_attr_a: GetFileAttributesAFn = undefined;
var orig_get_attr_ex_w: GetFileAttributesExWFn = undefined;
var orig_get_attr_ex_a: GetFileAttributesExAFn = undefined;
var orig_find_first_w: FindFirstFileWFn = undefined;
var orig_find_first_ex_w: FindFirstFileExWFn = undefined;
var orig_find_first_a: FindFirstFileAFn = undefined;
var orig_find_first_ex_a: FindFirstFileExAFn = undefined;
var orig_find_next_w: FindNextFileWFn = undefined;
var orig_find_next_a: FindNextFileAFn = undefined;
var orig_find_close: FindCloseFn = undefined;
var orig_ldr_load_dll: LdrLoadDllFn = undefined;

/// The folder of the game's executable, lowercase: where Windows looks for a DLL first.
var exe_dir_buf: [1024]u8 = undefined;
var exe_dir: []const u8 = "";

var active_manifest: ?*const manifest_mod.Manifest = null;
var log_fn: ?*const fn ([]const u8) void = null;

threadlocal var hook_depth: u32 = 0;

// ---------------------------------------------------------------------------
// Active FindFirst/FindNext tracking for virtualized directories

const MAX_FIND_SLOTS = 256;
const SENTINEL_BASE: usize = if (@sizeOf(usize) == 8) 0x7E57_0000_0000 else 0x7E57_0000;

const FindState = struct {
    in_use: bool = false,
    /// The handle returned to the caller (either the real handle or a sentinel).
    public_handle: HANDLE = INVALID_HANDLE,
    /// The real OS handle (INVALID_HANDLE when enumerating a purely virtual directory).
    real_handle: HANDLE = INVALID_HANDLE,
    real_done: bool = false,
    vdir: manifest_mod.VirtualDir = .{ .children = &.{}, .has_overrides = false },
    next_virtual: usize = 0,
    dir_lower_buf: [1024]u8 = undefined,
    dir_lower_len: usize = 0,
    pattern_buf: [MAX_PATH]u8 = undefined,
    pattern_len: usize = 0,
    yielded_hashes: [512]u64 = undefined,
    yielded_count: usize = 0,

    fn dirLower(self: *const FindState) []const u8 {
        return self.dir_lower_buf[0..self.dir_lower_len];
    }

    fn pattern(self: *const FindState) []const u8 {
        return self.pattern_buf[0..self.pattern_len];
    }

    fn markYielded(self: *FindState, name_lower: []const u8) void {
        if (self.yielded_count >= self.yielded_hashes.len) return;
        self.yielded_hashes[self.yielded_count] = std.hash.Wyhash.hash(0x5A3D, name_lower);
        self.yielded_count += 1;
    }

    fn wasYielded(self: *const FindState, name_lower: []const u8) bool {
        const h = std.hash.Wyhash.hash(0x5A3D, name_lower);
        for (self.yielded_hashes[0..self.yielded_count]) |x| {
            if (x == h) return true;
        }
        return false;
    }
};

var find_mutex: std.Thread.Mutex = .{};
var find_slots: [MAX_FIND_SLOTS]FindState = [_]FindState{.{}} ** MAX_FIND_SLOTS;

fn allocFindSlot(public_handle: ?HANDLE, real_handle: HANDLE, real_done: bool, vdir: manifest_mod.VirtualDir, dir_lower: []const u8, pattern: []const u8) ?*FindState {
    find_mutex.lock();
    defer find_mutex.unlock();
    for (&find_slots, 0..) |*slot, i| {
        if (!slot.in_use) {
            slot.* = .{};
            slot.in_use = true;
            slot.real_handle = real_handle;
            slot.public_handle = public_handle orelse @ptrFromInt(SENTINEL_BASE + i + 1);
            slot.real_done = real_done;
            slot.vdir = vdir;
            const dlen = @min(dir_lower.len, slot.dir_lower_buf.len);
            @memcpy(slot.dir_lower_buf[0..dlen], dir_lower[0..dlen]);
            slot.dir_lower_len = dlen;
            const plen = @min(pattern.len, slot.pattern_buf.len);
            @memcpy(slot.pattern_buf[0..plen], pattern[0..plen]);
            slot.pattern_len = plen;
            return slot;
        }
    }
    return null;
}

fn findSlot(handle: HANDLE) ?*FindState {
    find_mutex.lock();
    defer find_mutex.unlock();
    for (&find_slots) |*slot| {
        if (slot.in_use and slot.public_handle == handle) return slot;
    }
    return null;
}

fn freeFindSlot(handle: HANDLE) ?HANDLE {
    find_mutex.lock();
    defer find_mutex.unlock();
    for (&find_slots) |*slot| {
        if (slot.in_use and slot.public_handle == handle) {
            const real = slot.real_handle;
            slot.in_use = false;
            return real;
        }
    }
    return null;
}

// ---------------------------------------------------------------------------
// Helpers

fn logMsg(comptime fmt: []const u8, args: anytype) void {
    const f = log_fn orelse return;
    var buf: [512]u8 = undefined;
    const text = std.fmt.bufPrint(&buf, fmt, args) catch return;
    f(text);
}

fn isWriteAccess(access: DWORD) bool {
    return (access & (GENERIC_WRITE | FILE_WRITE_DATA | FILE_APPEND_DATA)) != 0;
}

/// Normalize a UTF-16 Win32 path into a lowercase UTF-8 buffer via `GetFullPathNameW`
/// and `path_util.normalizePath`. Returns null if the path cannot be normalized.
fn normalizeW(path: [*:0]const u16, out_buf: []u8) ?[]const u8 {
    var full_w: [1024]u16 = undefined;
    const n = GetFullPathNameW(path, full_w.len, &full_w, null);
    if (n == 0 or n >= full_w.len) return null;

    var utf8_tmp: [2048]u8 = undefined;
    const utf8_len = WideCharToMultiByte(65001, 0, &full_w, @intCast(n), &utf8_tmp, utf8_tmp.len, null, null);
    if (utf8_len <= 0) return null;

    var fba = std.heap.FixedBufferAllocator.init(out_buf);
    return path_util.normalizePath(fba.allocator(), utf8_tmp[0..@intCast(utf8_len)], true) catch null;
}

/// Normalize an ANSI/UTF-8 Win32 path into a lowercase UTF-8 buffer via `GetFullPathNameA`.
fn normalizeA(path: [*:0]const u8, out_buf: []u8) ?[]const u8 {
    var full_a: [1024]u8 = undefined;
    const n = GetFullPathNameA(path, full_a.len, &full_a, null);
    if (n == 0 or n >= full_a.len) return null;

    var fba = std.heap.FixedBufferAllocator.init(out_buf);
    return path_util.normalizePath(fba.allocator(), full_a[0..n], true) catch null;
}

/// Split a raw search pattern (e.g. `ChaosGame\CookedPCConsole\*.upk`) into
/// normalized lowercase `(dir_lower, wildcard)`.
fn splitSearchPatternW(pattern: [*:0]const u16, norm_buf: []u8, pat_buf: []u8) ?struct { dir: []const u8, wildcard: []const u8 } {
    var full_w: [1024]u16 = undefined;
    const n = GetFullPathNameW(pattern, full_w.len, &full_w, null);
    if (n == 0 or n >= full_w.len) return null;

    var utf8_tmp: [2048]u8 = undefined;
    const utf8_len = WideCharToMultiByte(65001, 0, &full_w, @intCast(n), &utf8_tmp, utf8_tmp.len, null, null);
    if (utf8_len <= 0) return null;

    const full_utf8 = utf8_tmp[0..@intCast(utf8_len)];
    const sep_idx = std.mem.lastIndexOfAny(u8, full_utf8, "\\/") orelse return null;
    const dir_raw = full_utf8[0..sep_idx];
    const wild_raw = full_utf8[sep_idx + 1 ..];

    var fba = std.heap.FixedBufferAllocator.init(norm_buf);
    const dir_lower = path_util.normalizePath(fba.allocator(), dir_raw, true) catch return null;
    const wlen = @min(wild_raw.len, pat_buf.len);
    @memcpy(pat_buf[0..wlen], wild_raw[0..wlen]);
    return .{ .dir = dir_lower, .wildcard = pat_buf[0..wlen] };
}

fn splitSearchPatternA(pattern: [*:0]const u8, norm_buf: []u8, pat_buf: []u8) ?struct { dir: []const u8, wildcard: []const u8 } {
    var full_a: [1024]u8 = undefined;
    const n = GetFullPathNameA(pattern, full_a.len, &full_a, null);
    if (n == 0 or n >= full_a.len) return null;

    const full_utf8 = full_a[0..n];
    const sep_idx = std.mem.lastIndexOfAny(u8, full_utf8, "\\/") orelse return null;
    const dir_raw = full_utf8[0..sep_idx];
    const wild_raw = full_utf8[sep_idx + 1 ..];

    var fba = std.heap.FixedBufferAllocator.init(norm_buf);
    const dir_lower = path_util.normalizePath(fba.allocator(), dir_raw, true) catch return null;
    const wlen = @min(wild_raw.len, pat_buf.len);
    @memcpy(pat_buf[0..wlen], wild_raw[0..wlen]);
    return .{ .dir = dir_lower, .wildcard = pat_buf[0..wlen] };
}

fn entryNameLowerW(name_w: *const [MAX_PATH]u16, out: []u8) []const u8 {
    var len: usize = 0;
    while (len < MAX_PATH and name_w[len] != 0) : (len += 1) {}
    const n = WideCharToMultiByte(65001, 0, name_w, @intCast(len), out.ptr, @intCast(out.len), null, null);
    if (n <= 0) return "";
    const slice = out[0..@intCast(n)];
    for (slice) |*c| c.* = std.ascii.toLower(c.*);
    return slice;
}

fn entryNameLowerA(name_a: *const [MAX_PATH]u8, out: []u8) []const u8 {
    var len: usize = 0;
    while (len < MAX_PATH and name_a[len] != 0 and len < out.len) : (len += 1) {
        out[len] = std.ascii.toLower(name_a[len]);
    }
    return out[0..len];
}

fn patchFindDataW(data: *WIN32_FIND_DATAW, entry: *const manifest_mod.RedirectEntry) void {
    var info: WIN32_FILE_ATTRIBUTE_DATA = undefined;
    if (orig_get_attr_ex_w(entry.target_w.ptr, 0, &info) != 0) {
        data.attributes = info.attributes;
        data.creation_time = info.creation_time;
        data.last_access_time = info.last_access_time;
        data.last_write_time = info.last_write_time;
        data.size_high = info.size_high;
        data.size_low = info.size_low;
    }
}

fn patchFindDataA(data: *WIN32_FIND_DATAA, entry: *const manifest_mod.RedirectEntry) void {
    var info: WIN32_FILE_ATTRIBUTE_DATA = undefined;
    if (orig_get_attr_ex_w(entry.target_w.ptr, 0, &info) != 0) {
        data.attributes = info.attributes;
        data.creation_time = info.creation_time;
        data.last_access_time = info.last_access_time;
        data.last_write_time = info.last_write_time;
        data.size_high = info.size_high;
        data.size_low = info.size_low;
    }
}

fn fillVirtualFindDataW(data: *WIN32_FIND_DATAW, child: manifest_mod.VirtualChild) void {
    data.* = std.mem.zeroes(WIN32_FIND_DATAW);
    switch (child) {
        .file => |entry| {
            const len = @min(entry.name_w.len, MAX_PATH - 1);
            @memcpy(data.name[0..len], entry.name_w[0..len]);
            data.name[len] = 0;
            var info: WIN32_FILE_ATTRIBUTE_DATA = undefined;
            if (orig_get_attr_ex_w(entry.target_w.ptr, 0, &info) != 0) {
                data.attributes = info.attributes;
                data.creation_time = info.creation_time;
                data.last_access_time = info.last_access_time;
                data.last_write_time = info.last_write_time;
                data.size_high = info.size_high;
                data.size_low = info.size_low;
            } else {
                data.attributes = 0x80; // FILE_ATTRIBUTE_NORMAL
            }
        },
        .dir => |d| {
            const len = @min(d.name_w.len, MAX_PATH - 1);
            @memcpy(data.name[0..len], d.name_w[0..len]);
            data.name[len] = 0;
            data.attributes = FILE_ATTRIBUTE_DIRECTORY;
        },
    }
}

fn fillVirtualFindDataA(data: *WIN32_FIND_DATAA, child: manifest_mod.VirtualChild) void {
    data.* = std.mem.zeroes(WIN32_FIND_DATAA);
    switch (child) {
        .file => |entry| {
            const len = @min(entry.name_a.len, MAX_PATH - 1);
            @memcpy(data.name[0..len], entry.name_a[0..len]);
            data.name[len] = 0;
            var info: WIN32_FILE_ATTRIBUTE_DATA = undefined;
            if (orig_get_attr_ex_w(entry.target_w.ptr, 0, &info) != 0) {
                data.attributes = info.attributes;
                data.creation_time = info.creation_time;
                data.last_access_time = info.last_access_time;
                data.last_write_time = info.last_write_time;
                data.size_high = info.size_high;
                data.size_low = info.size_low;
            } else {
                data.attributes = 0x80;
            }
        },
        .dir => |d| {
            const len = @min(d.name_a.len, MAX_PATH - 1);
            @memcpy(data.name[0..len], d.name_a[0..len]);
            data.name[len] = 0;
            data.attributes = FILE_ATTRIBUTE_DIRECTORY;
        },
    }
}

fn childNameLower(child: manifest_mod.VirtualChild) []const u8 {
    return switch (child) {
        .file => |e| e.name_lower,
        .dir => |d| d.name_lower,
    };
}

fn nextVirtualChild(slot: *FindState) ?manifest_mod.VirtualChild {
    while (slot.next_virtual < slot.vdir.children.len) {
        const child = slot.vdir.children[slot.next_virtual];
        slot.next_virtual += 1;
        const name_lower = childNameLower(child);
        if (slot.wasYielded(name_lower)) continue;
        if (!path_util.wildcardMatch(slot.pattern(), name_lower)) continue;
        slot.markYielded(name_lower);
        return child;
    }
    return null;
}

fn maybePatchRealEntryW(m: *const manifest_mod.Manifest, slot: *FindState, data: *WIN32_FIND_DATAW) void {
    var name_buf: [MAX_PATH]u8 = undefined;
    const name_lower = entryNameLowerW(&data.name, &name_buf);
    if (name_lower.len == 0) return;
    slot.markYielded(name_lower);
    if (!slot.vdir.has_overrides) return;
    var full_buf: [1400]u8 = undefined;
    const full = std.fmt.bufPrint(&full_buf, "{s}\\{s}", .{ slot.dirLower(), name_lower }) catch return;
    if (m.lookupFile(full)) |entry| {
        patchFindDataW(data, entry);
    }
}

fn maybePatchRealEntryA(m: *const manifest_mod.Manifest, slot: *FindState, data: *WIN32_FIND_DATAA) void {
    var name_buf: [MAX_PATH]u8 = undefined;
    const name_lower = entryNameLowerA(&data.name, &name_buf);
    if (name_lower.len == 0) return;
    slot.markYielded(name_lower);
    if (!slot.vdir.has_overrides) return;
    var full_buf: [1400]u8 = undefined;
    const full = std.fmt.bufPrint(&full_buf, "{s}\\{s}", .{ slot.dirLower(), name_lower }) catch return;
    if (m.lookupFile(full)) |entry| {
        patchFindDataA(data, entry);
    }
}

// ---------------------------------------------------------------------------
// Hooks

fn hookCreateFileW(name: ?[*:0]const u16, access: DWORD, share: DWORD, security: ?*anyopaque, disposition: DWORD, flags: DWORD, template: ?HANDLE) callconv(.winapi) HANDLE {
    if (hook_depth > 0 or name == null) return orig_create_file_w(name.?, access, share, security, disposition, flags, template);
    const m = active_manifest orelse return orig_create_file_w(name.?, access, share, security, disposition, flags, template);
    hook_depth += 1;
    defer hook_depth -= 1;

    const saved_err = GetLastError();
    var norm_buf: [2048]u8 = undefined;
    if (normalizeW(name.?, &norm_buf)) |norm| {
        if (m.lookupFile(norm)) |entry| {
            // Protect shared store files from accidental writes.
            if (isWriteAccess(access) and !entry.is_resolved) {
                logMsg("CreateFileW write refused on shared store file: {s}", .{norm});
                SetLastError(saved_err);
                return orig_create_file_w(name.?, access, share, security, disposition, flags, template);
            }
            return orig_create_file_w(entry.target_w.ptr, access, share, security, disposition, flags, template);
        }
    }
    SetLastError(saved_err);
    return orig_create_file_w(name.?, access, share, security, disposition, flags, template);
}

fn hookCreateFileA(name: ?[*:0]const u8, access: DWORD, share: DWORD, security: ?*anyopaque, disposition: DWORD, flags: DWORD, template: ?HANDLE) callconv(.winapi) HANDLE {
    if (hook_depth > 0 or name == null) return orig_create_file_a(name.?, access, share, security, disposition, flags, template);
    const m = active_manifest orelse return orig_create_file_a(name.?, access, share, security, disposition, flags, template);
    hook_depth += 1;
    defer hook_depth -= 1;

    const saved_err = GetLastError();
    var norm_buf: [2048]u8 = undefined;
    if (normalizeA(name.?, &norm_buf)) |norm| {
        if (m.lookupFile(norm)) |entry| {
            if (isWriteAccess(access) and !entry.is_resolved) {
                logMsg("CreateFileA write refused on shared store file: {s}", .{norm});
                SetLastError(saved_err);
                return orig_create_file_a(name.?, access, share, security, disposition, flags, template);
            }
            return orig_create_file_w(entry.target_w.ptr, access, share, security, disposition, flags, template);
        }
    }
    SetLastError(saved_err);
    return orig_create_file_a(name.?, access, share, security, disposition, flags, template);
}

fn hookGetFileAttributesW(name: ?[*:0]const u16) callconv(.winapi) DWORD {
    if (hook_depth > 0 or name == null) return orig_get_attr_w(name.?);
    const m = active_manifest orelse return orig_get_attr_w(name.?);
    hook_depth += 1;
    defer hook_depth -= 1;

    const saved_err = GetLastError();
    var norm_buf: [2048]u8 = undefined;
    if (normalizeW(name.?, &norm_buf)) |norm| {
        if (m.lookupFile(norm)) |entry| {
            return orig_get_attr_w(entry.target_w.ptr);
        }
        if (m.lookupDir(norm) != null) {
            const real = orig_get_attr_w(name.?);
            if (real != INVALID_FILE_ATTRIBUTES) return real;
            SetLastError(0);
            return FILE_ATTRIBUTE_DIRECTORY;
        }
    }
    SetLastError(saved_err);
    return orig_get_attr_w(name.?);
}

fn hookGetFileAttributesA(name: ?[*:0]const u8) callconv(.winapi) DWORD {
    if (hook_depth > 0 or name == null) return orig_get_attr_a(name.?);
    const m = active_manifest orelse return orig_get_attr_a(name.?);
    hook_depth += 1;
    defer hook_depth -= 1;

    const saved_err = GetLastError();
    var norm_buf: [2048]u8 = undefined;
    if (normalizeA(name.?, &norm_buf)) |norm| {
        if (m.lookupFile(norm)) |entry| {
            return orig_get_attr_w(entry.target_w.ptr);
        }
        if (m.lookupDir(norm) != null) {
            const real = orig_get_attr_a(name.?);
            if (real != INVALID_FILE_ATTRIBUTES) return real;
            SetLastError(0);
            return FILE_ATTRIBUTE_DIRECTORY;
        }
    }
    SetLastError(saved_err);
    return orig_get_attr_a(name.?);
}

fn hookGetFileAttributesExW(name: ?[*:0]const u16, level: u32, info: *WIN32_FILE_ATTRIBUTE_DATA) callconv(.winapi) BOOL {
    if (hook_depth > 0 or name == null) return orig_get_attr_ex_w(name.?, level, info);
    const m = active_manifest orelse return orig_get_attr_ex_w(name.?, level, info);
    hook_depth += 1;
    defer hook_depth -= 1;

    const saved_err = GetLastError();
    var norm_buf: [2048]u8 = undefined;
    if (normalizeW(name.?, &norm_buf)) |norm| {
        if (m.lookupFile(norm)) |entry| {
            return orig_get_attr_ex_w(entry.target_w.ptr, level, info);
        }
        if (m.lookupDir(norm) != null) {
            const ok = orig_get_attr_ex_w(name.?, level, info);
            if (ok != 0) return ok;
            info.* = std.mem.zeroes(WIN32_FILE_ATTRIBUTE_DATA);
            info.attributes = FILE_ATTRIBUTE_DIRECTORY;
            SetLastError(0);
            return 1;
        }
    }
    SetLastError(saved_err);
    return orig_get_attr_ex_w(name.?, level, info);
}

fn hookGetFileAttributesExA(name: ?[*:0]const u8, level: u32, info: *WIN32_FILE_ATTRIBUTE_DATA) callconv(.winapi) BOOL {
    if (hook_depth > 0 or name == null) return orig_get_attr_ex_a(name.?, level, info);
    const m = active_manifest orelse return orig_get_attr_ex_a(name.?, level, info);
    hook_depth += 1;
    defer hook_depth -= 1;

    const saved_err = GetLastError();
    var norm_buf: [2048]u8 = undefined;
    if (normalizeA(name.?, &norm_buf)) |norm| {
        if (m.lookupFile(norm)) |entry| {
            return orig_get_attr_ex_w(entry.target_w.ptr, level, info);
        }
        if (m.lookupDir(norm) != null) {
            const ok = orig_get_attr_ex_a(name.?, level, info);
            if (ok != 0) return ok;
            info.* = std.mem.zeroes(WIN32_FILE_ATTRIBUTE_DATA);
            info.attributes = FILE_ATTRIBUTE_DIRECTORY;
            SetLastError(0);
            return 1;
        }
    }
    SetLastError(saved_err);
    return orig_get_attr_ex_a(name.?, level, info);
}

fn hookFindFirstFileExW(pattern: ?[*:0]const u16, info_level: u32, data: *WIN32_FIND_DATAW, search_op: u32, filter: ?*anyopaque, flags: DWORD) callconv(.winapi) HANDLE {
    if (hook_depth > 0 or pattern == null) return orig_find_first_ex_w(pattern.?, info_level, data, search_op, filter, flags);
    const m = active_manifest orelse return orig_find_first_ex_w(pattern.?, info_level, data, search_op, filter, flags);
    hook_depth += 1;
    defer hook_depth -= 1;

    var norm_buf: [2048]u8 = undefined;
    var pat_buf: [MAX_PATH]u8 = undefined;
    const split = splitSearchPatternW(pattern.?, &norm_buf, &pat_buf) orelse {
        return orig_find_first_ex_w(pattern.?, info_level, data, search_op, filter, flags);
    };
    const vdir = m.lookupDir(split.dir) orelse {
        return orig_find_first_ex_w(pattern.?, info_level, data, search_op, filter, flags);
    };

    const handle = orig_find_first_ex_w(pattern.?, info_level, data, search_op, filter, flags);
    if (handle != INVALID_HANDLE) {
        if (allocFindSlot(handle, handle, false, vdir, split.dir, split.wildcard)) |slot| {
            maybePatchRealEntryW(m, slot, data);
        }
        return handle;
    }

    // Real dir had no match (or doesn't exist): try virtual children.
    if (vdir.children.len == 0) return INVALID_HANDLE;
    const slot = allocFindSlot(null, INVALID_HANDLE, true, vdir, split.dir, split.wildcard) orelse return INVALID_HANDLE;
    if (nextVirtualChild(slot)) |child| {
        fillVirtualFindDataW(data, child);
        SetLastError(0);
        return slot.public_handle;
    }
    _ = freeFindSlot(slot.public_handle);
    SetLastError(ERROR_FILE_NOT_FOUND);
    return INVALID_HANDLE;
}

fn hookFindFirstFileW(pattern: ?[*:0]const u16, data: *WIN32_FIND_DATAW) callconv(.winapi) HANDLE {
    if (hook_depth > 0 or pattern == null) return orig_find_first_w(pattern.?, data);
    return hookFindFirstFileExW(pattern, 0, data, 0, null, 0);
}

fn hookFindFirstFileExA(pattern: ?[*:0]const u8, info_level: u32, data: *WIN32_FIND_DATAA, search_op: u32, filter: ?*anyopaque, flags: DWORD) callconv(.winapi) HANDLE {
    if (hook_depth > 0 or pattern == null) return orig_find_first_ex_a(pattern.?, info_level, data, search_op, filter, flags);
    const m = active_manifest orelse return orig_find_first_ex_a(pattern.?, info_level, data, search_op, filter, flags);
    hook_depth += 1;
    defer hook_depth -= 1;

    var norm_buf: [2048]u8 = undefined;
    var pat_buf: [MAX_PATH]u8 = undefined;
    const split = splitSearchPatternA(pattern.?, &norm_buf, &pat_buf) orelse {
        return orig_find_first_ex_a(pattern.?, info_level, data, search_op, filter, flags);
    };
    const vdir = m.lookupDir(split.dir) orelse {
        return orig_find_first_ex_a(pattern.?, info_level, data, search_op, filter, flags);
    };

    const handle = orig_find_first_ex_a(pattern.?, info_level, data, search_op, filter, flags);
    if (handle != INVALID_HANDLE) {
        if (allocFindSlot(handle, handle, false, vdir, split.dir, split.wildcard)) |slot| {
            maybePatchRealEntryA(m, slot, data);
        }
        return handle;
    }

    if (vdir.children.len == 0) return INVALID_HANDLE;
    const slot = allocFindSlot(null, INVALID_HANDLE, true, vdir, split.dir, split.wildcard) orelse return INVALID_HANDLE;
    if (nextVirtualChild(slot)) |child| {
        fillVirtualFindDataA(data, child);
        SetLastError(0);
        return slot.public_handle;
    }
    _ = freeFindSlot(slot.public_handle);
    SetLastError(ERROR_FILE_NOT_FOUND);
    return INVALID_HANDLE;
}

fn hookFindFirstFileA(pattern: ?[*:0]const u8, data: *WIN32_FIND_DATAA) callconv(.winapi) HANDLE {
    if (hook_depth > 0 or pattern == null) return orig_find_first_a(pattern.?, data);
    return hookFindFirstFileExA(pattern, 0, data, 0, null, 0);
}

fn hookFindNextFileW(handle: HANDLE, data: *WIN32_FIND_DATAW) callconv(.winapi) BOOL {
    if (hook_depth > 0) return orig_find_next_w(handle, data);
    const m = active_manifest orelse return orig_find_next_w(handle, data);
    const slot = findSlot(handle) orelse return orig_find_next_w(handle, data);
    hook_depth += 1;
    defer hook_depth -= 1;

    if (!slot.real_done and slot.real_handle != INVALID_HANDLE) {
        if (orig_find_next_w(slot.real_handle, data) != 0) {
            maybePatchRealEntryW(m, slot, data);
            return 1;
        }
        slot.real_done = true;
    }
    if (nextVirtualChild(slot)) |child| {
        fillVirtualFindDataW(data, child);
        SetLastError(0);
        return 1;
    }
    SetLastError(ERROR_NO_MORE_FILES);
    return 0;
}

fn hookFindNextFileA(handle: HANDLE, data: *WIN32_FIND_DATAA) callconv(.winapi) BOOL {
    if (hook_depth > 0) return orig_find_next_a(handle, data);
    const m = active_manifest orelse return orig_find_next_a(handle, data);
    const slot = findSlot(handle) orelse return orig_find_next_a(handle, data);
    hook_depth += 1;
    defer hook_depth -= 1;

    if (!slot.real_done and slot.real_handle != INVALID_HANDLE) {
        if (orig_find_next_a(slot.real_handle, data) != 0) {
            maybePatchRealEntryA(m, slot, data);
            return 1;
        }
        slot.real_done = true;
    }
    if (nextVirtualChild(slot)) |child| {
        fillVirtualFindDataA(data, child);
        SetLastError(0);
        return 1;
    }
    SetLastError(ERROR_NO_MORE_FILES);
    return 0;
}

fn hookFindClose(handle: HANDLE) callconv(.winapi) BOOL {
    if (hook_depth > 0) return orig_find_close(handle);
    hook_depth += 1;
    defer hook_depth -= 1;

    if (freeFindSlot(handle)) |real| {
        if (real == INVALID_HANDLE) return 1;
        return orig_find_close(real);
    }
    return orig_find_close(handle);
}

/// The mod's file for a DLL about to be loaded, or null when no mod has one.
fn redirectedDll(m: *const manifest_mod.Manifest, search_path: usize, name: *const UNICODE_STRING) ?*const manifest_mod.RedirectEntry {
    const source = name.buffer orelse return null;
    const len = name.length / 2;
    var name_w: [1024]u16 = undefined;
    if (len == 0 or len >= name_w.len) return null;
    @memcpy(name_w[0..len], source[0..len]);
    name_w[len] = 0;

    var utf8: [2048]u8 = undefined;
    const utf8_len = WideCharToMultiByte(65001, 0, &name_w, @intCast(len), &utf8, utf8.len, null, null);
    if (utf8_len <= 0) return null;
    const text = utf8[0..@intCast(utf8_len)];

    var path_buf: [2048]u8 = undefined;
    if (std.mem.indexOfAny(u8, text, "\\/:") != null) {
        const path = normalizeW(@ptrCast(&name_w), &path_buf) orelse return null;
        return m.lookupFile(path);
    }
    const path = dll_util.besideExecutable(&path_buf, exe_dir, text, search_path) orelse return null;
    const entry = m.lookupFile(path) orelse return null;
    // A plain name means the module that already has it, wherever that one came from.
    if (GetModuleHandleW(entry.name_w.ptr) != null) return null;
    return entry;
}

fn hookLdrLoadDll(search_path: usize, characteristics: ?*u32, name: *const UNICODE_STRING, handle: *?*anyopaque) callconv(.winapi) i32 {
    // No recursion guard: a DLL may load others while it starts, and those can be a mod's too.
    if (active_manifest) |m| {
        const saved_err = GetLastError();
        const redirected = redirectedDll(m, search_path, name);
        SetLastError(saved_err);
        if (redirected) |entry| {
            const size: u16 = @intCast(entry.target_w.len * 2);
            const target: UNICODE_STRING = .{ .length = size, .maximum_length = size + 2, .buffer = entry.target_w.ptr };
            logMsg("loading {s}", .{entry.target_utf8});
            return orig_ldr_load_dll(search_path, characteristics, &target, handle);
        }
    }
    return orig_ldr_load_dll(search_path, characteristics, name, handle);
}

// ---------------------------------------------------------------------------
// Installation

fn findExecutableDir() void {
    var name_w: [1024]u16 = undefined;
    const n = GetModuleFileNameW(null, &name_w, name_w.len);
    if (n == 0 or n >= name_w.len) return;
    const path = normalizeW(@ptrCast(&name_w), &exe_dir_buf) orelse return;
    exe_dir = path_util.splitDirName(path).dir;
}

fn attachOne(comptime name: [:0]const u8, k32: *anyopaque, original: anytype, hook: anytype) bool {
    const proc = GetProcAddress(k32, name) orelse {
        logMsg("hook {s}: export not found", .{name});
        return false;
    };
    original.* = @ptrCast(proc);
    detourz.attach(@ptrCast(original), @constCast(hook)) catch {
        logMsg("hook {s}: detour failed", .{name});
        return false;
    };
    return true;
}

pub fn install(manifest: *const manifest_mod.Manifest, logger: ?*const fn ([]const u8) void) bool {
    active_manifest = manifest;
    log_fn = logger;

    const k32 = GetModuleHandleW(std.unicode.utf8ToUtf16LeStringLiteral("kernel32.dll")) orelse return false;
    const ntdll = GetModuleHandleW(std.unicode.utf8ToUtf16LeStringLiteral("ntdll.dll")) orelse return false;
    findExecutableDir();

    detourz.transactionBegin() catch return false;
    detourz.updateThread(GetCurrentThread()) catch {};

    var ok = true;
    ok = attachOne("CreateFileW", k32, &orig_create_file_w, &hookCreateFileW) and ok;
    ok = attachOne("CreateFileA", k32, &orig_create_file_a, &hookCreateFileA) and ok;
    ok = attachOne("GetFileAttributesW", k32, &orig_get_attr_w, &hookGetFileAttributesW) and ok;
    ok = attachOne("GetFileAttributesA", k32, &orig_get_attr_a, &hookGetFileAttributesA) and ok;
    ok = attachOne("GetFileAttributesExW", k32, &orig_get_attr_ex_w, &hookGetFileAttributesExW) and ok;
    ok = attachOne("GetFileAttributesExA", k32, &orig_get_attr_ex_a, &hookGetFileAttributesExA) and ok;
    ok = attachOne("FindFirstFileW", k32, &orig_find_first_w, &hookFindFirstFileW) and ok;
    ok = attachOne("FindFirstFileExW", k32, &orig_find_first_ex_w, &hookFindFirstFileExW) and ok;
    ok = attachOne("FindFirstFileA", k32, &orig_find_first_a, &hookFindFirstFileA) and ok;
    ok = attachOne("FindFirstFileExA", k32, &orig_find_first_ex_a, &hookFindFirstFileExA) and ok;
    ok = attachOne("FindNextFileW", k32, &orig_find_next_w, &hookFindNextFileW) and ok;
    ok = attachOne("FindNextFileA", k32, &orig_find_next_a, &hookFindNextFileA) and ok;
    ok = attachOne("FindClose", k32, &orig_find_close, &hookFindClose) and ok;
    ok = attachOne("LdrLoadDll", ntdll, &orig_ldr_load_dll, &hookLdrLoadDll) and ok;

    detourz.transactionCommit() catch {
        logMsg("modloader: detour transaction commit failed", .{});
        return false;
    };
    logMsg("modloader: installed {} hooks ({} redirected file(s))", .{ @as(u32, if (ok) 14 else 0), manifest.count });
    return ok;
}
