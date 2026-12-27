//! Tempest V3 runtime modloader DLL.
//!
//! Hooks Win32 filesystem calls (`CreateFileW/A`, `GetFileAttributesW/A`,
//! `GetFileAttributesExW/A`, `FindFirstFileW/ExW/A/ExA`, `FindNextFileW/A`,
//! `FindClose`) and redirects game file reads according to
//! `<game>\.tempest\v3\manifest.json`. Zero game files are modified on disk.

const std = @import("std");
const windows = std.os.windows;
const path_util = @import("modloader/path.zig");
const manifest_mod = @import("modloader/manifest.zig");
const hooks = @import("modloader/hooks.zig");

const BOOL = windows.BOOL;
const HANDLE = windows.HANDLE;
const INVALID_HANDLE: HANDLE = @ptrFromInt(std.math.maxInt(usize));

extern "kernel32" fn CreateFileW(name: [*:0]const u16, access: u32, share: u32, security: ?*anyopaque, disposition: u32, flags: u32, template: ?HANDLE) callconv(.winapi) HANDLE;
extern "kernel32" fn ReadFile(file: HANDLE, buffer: [*]u8, len: u32, read: *u32, overlapped: ?*anyopaque) callconv(.winapi) BOOL;
extern "kernel32" fn WriteFile(file: HANDLE, buffer: [*]const u8, len: u32, written: ?*u32, overlapped: ?*anyopaque) callconv(.winapi) BOOL;
extern "kernel32" fn CloseHandle(handle: HANDLE) callconv(.winapi) BOOL;
extern "kernel32" fn GetFileSizeEx(file: HANDLE, size: *i64) callconv(.winapi) BOOL;
extern "kernel32" fn GetTempPathW(len: u32, buffer: [*]u16) callconv(.winapi) u32;
extern "kernel32" fn GetEnvironmentVariableW(name: [*:0]const u16, buffer: [*]u16, size: u32) callconv(.winapi) u32;
extern "kernel32" fn GetModuleFileNameW(module: ?*anyopaque, buffer: [*]u16, size: u32) callconv(.winapi) u32;
extern "kernel32" fn GetFileAttributesW(name: [*:0]const u16) callconv(.winapi) u32;
extern "kernel32" fn GetTickCount() callconv(.winapi) u32;
extern "kernel32" fn WideCharToMultiByte(code_page: u32, flags: u32, src: [*]const u16, src_len: i32, dst: ?[*]u8, dst_len: i32, default_char: ?*const u8, used_default: ?*BOOL) callconv(.winapi) i32;

var log_file: ?HANDLE = null;
var log_mutex: std.Thread.Mutex = .{};
var loaded_manifest: manifest_mod.Manifest = undefined;

fn getEnvUtf8(allocator: std.mem.Allocator, name_w: [*:0]const u16) ?[]u8 {
    var wbuf: [1024]u16 = undefined;
    const n = GetEnvironmentVariableW(name_w, &wbuf, wbuf.len);
    if (n == 0 or n >= wbuf.len) return null;
    var ubuf: [2048]u8 = undefined;
    const ulen = WideCharToMultiByte(65001, 0, &wbuf, @intCast(n), &ubuf, ubuf.len, null, null);
    if (ulen <= 0) return null;
    return allocator.dupe(u8, ubuf[0..@intCast(ulen)]) catch null;
}

fn openLog() void {
    var path: [512]u16 = undefined;
    const env_len = GetEnvironmentVariableW(std.unicode.utf8ToUtf16LeStringLiteral("TEMPEST_V3_LOG"), &path, path.len);
    if (env_len > 0 and env_len < path.len) {
        path[env_len] = 0;
        const f = CreateFileW(@ptrCast(&path), 0x40000000, 1, null, 2, 0x80, null);
        if (f != INVALID_HANDLE) {
            log_file = f;
            return;
        }
    }
    const n = GetTempPathW(260, &path);
    if (n == 0 or n > 260) return;
    const name = std.unicode.utf8ToUtf16LeStringLiteral("tempest-modloader.log");
    @memcpy(path[n .. n + name.len], name);
    path[n + name.len] = 0;
    const f = CreateFileW(@ptrCast(&path), 0x40000000, 1, null, 2, 0x80, null);
    if (f != INVALID_HANDLE) log_file = f;
}

fn writeLogLine(msg: []const u8) void {
    const file = log_file orelse return;
    var buf: [640]u8 = undefined;
    const line = std.fmt.bufPrint(&buf, "[{d:>8}] {s}\r\n", .{ GetTickCount(), msg }) catch return;
    log_mutex.lock();
    defer log_mutex.unlock();
    _ = WriteFile(file, line.ptr, @intCast(line.len), null, null);
}

fn logFmt(comptime fmt: []const u8, args: anytype) void {
    var buf: [512]u8 = undefined;
    const text = std.fmt.bufPrint(&buf, fmt, args) catch return;
    writeLogLine(text);
}

fn fileExistsUtf8(allocator: std.mem.Allocator, p: []const u8) bool {
    const w = path_util.utf8ToUtf16Z(allocator, p) catch return false;
    defer allocator.free(w);
    return GetFileAttributesW(w.ptr) != 0xFFFFFFFF;
}

fn readFileAllUtf8(allocator: std.mem.Allocator, p: []const u8) ?[]u8 {
    const w = path_util.utf8ToUtf16Z(allocator, p) catch return null;
    defer allocator.free(w);
    const f = CreateFileW(w.ptr, 0x80000000, 1 | 2 | 4, null, 3, 0x80, null);
    if (f == INVALID_HANDLE) return null;
    defer _ = CloseHandle(f);
    var size: i64 = 0;
    if (GetFileSizeEx(f, &size) == 0 or size <= 0 or size > 64 * 1024 * 1024) return null;
    const buf = allocator.alloc(u8, @intCast(size)) catch return null;
    var total: usize = 0;
    while (total < buf.len) {
        var read: u32 = 0;
        const want: u32 = @intCast(@min(buf.len - total, 1 << 20));
        if (ReadFile(f, buf.ptr + total, want, &read, null) == 0 or read == 0) break;
        total += read;
    }
    return buf[0..total];
}

fn discoverGameRoot(allocator: std.mem.Allocator) ?[]u8 {
    if (getEnvUtf8(allocator, std.unicode.utf8ToUtf16LeStringLiteral("TEMPEST_V3_GAME_ROOT"))) |env_root| {
        const win = path_util.toWindowsPath(allocator, env_root) catch env_root;
        return win;
    }
    var wbuf: [1024]u16 = undefined;
    const n = GetModuleFileNameW(null, &wbuf, wbuf.len);
    if (n == 0 or n >= wbuf.len) return null;
    var ubuf: [2048]u8 = undefined;
    const ulen = WideCharToMultiByte(65001, 0, &wbuf, @intCast(n), &ubuf, ubuf.len, null, null);
    if (ulen <= 0) return null;

    var cur = path_util.normalizePath(allocator, ubuf[0..@intCast(ulen)], false) catch return null;
    var depth: usize = 0;
    while (depth < 5) : (depth += 1) {
        const split = path_util.splitDirName(cur);
        if (split.dir.len == 0 or std.mem.eql(u8, split.dir, cur)) break;
        cur = allocator.dupe(u8, split.dir) catch return null;
        const probe = std.fmt.allocPrint(allocator, "{s}\\.tempest\\v3\\manifest.json", .{cur}) catch continue;
        defer allocator.free(probe);
        if (fileExistsUtf8(allocator, probe)) {
            return cur;
        }
    }
    return null;
}

fn install() void {
    const gpa = std.heap.page_allocator;

    if (getEnvUtf8(gpa, std.unicode.utf8ToUtf16LeStringLiteral("TEMPEST_V3_DISABLE"))) |val| {
        defer gpa.free(val);
        if (std.mem.eql(u8, val, "1") or std.ascii.eqlIgnoreCase(val, "true")) {
            return;
        }
    }

    openLog();

    const game_root = discoverGameRoot(gpa);
    const env_manifest = getEnvUtf8(gpa, std.unicode.utf8ToUtf16LeStringLiteral("TEMPEST_V3_MANIFEST"));
    defer if (env_manifest) |m| gpa.free(m);

    const manifest_path = blk: {
        if (env_manifest) |m| {
            break :blk path_util.toWindowsPath(gpa, m) catch {
                writeLogLine("modloader: failed to normalize TEMPEST_V3_MANIFEST");
                return;
            };
        }
        if (game_root) |gr| {
            break :blk std.fmt.allocPrint(gpa, "{s}\\.tempest\\v3\\manifest.json", .{gr}) catch return;
        }
        writeLogLine("modloader: no game root or manifest found");
        return;
    };
    defer gpa.free(manifest_path);

    const json_bytes = readFileAllUtf8(gpa, manifest_path) orelse {
        logFmt("modloader: manifest not found or empty: {s}", .{manifest_path});
        return;
    };
    defer gpa.free(json_bytes);

    loaded_manifest = manifest_mod.parse(gpa, json_bytes, game_root) catch |err| {
        logFmt("modloader: failed to parse manifest ({s}): {}", .{ manifest_path, err });
        return;
    };

    if (loaded_manifest.count == 0) {
        logFmt("modloader: manifest has 0 entries, no hooks installed", .{});
        return;
    }

    logFmt("modloader: loaded {d} entries from {s} (gameRoot={s})", .{
        loaded_manifest.count,
        manifest_path,
        loaded_manifest.game_root_lower,
    });
    _ = hooks.install(&loaded_manifest, writeLogLine);
}

pub export fn DllMain(inst: windows.HINSTANCE, reason: u32, reserved: ?*anyopaque) windows.BOOL {
    _ = inst;
    _ = reserved;
    // DLL_PROCESS_ATTACH. Never fail the load: if no manifest is present, just do nothing.
    if (reason == 1) install();
    return windows.TRUE;
}
