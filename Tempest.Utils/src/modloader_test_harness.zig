//! Small Win32 test harness executed under Wine via `inject64.exe --launch` to
//! verify all Tempest V3 modloader hooks end-to-end.
//!
//! Expects argv[1] = Windows path to the temporary game root containing:
//!   - ChaosGame\Config\DefaultEngine.ini        (pristine, overridden by manifest)
//!   - ChaosGame\CookedPCConsole\Existing.upk    (pristine, overridden by store file)
//!   - Virtual file (NOT on disk):
//!       ChaosGame\CookedPCConsole\VirtualAdd.upk
//!   - Virtual subdirectory (NOT on disk):
//!       ChaosGame\VirtualDir\Nested.bin
//!   - Write-protection target (store-backed):
//!       ChaosGame\CookedPCConsole\ReadOnlyStore.upk

const std = @import("std");
const windows = std.os.windows;

const BOOL = windows.BOOL;
const HANDLE = windows.HANDLE;
const DWORD = windows.DWORD;
const INVALID_HANDLE: HANDLE = @ptrFromInt(std.math.maxInt(usize));
const INVALID_FILE_ATTRIBUTES: DWORD = 0xFFFFFFFF;
const FILE_ATTRIBUTE_DIRECTORY: DWORD = 0x10;
const GENERIC_READ: DWORD = 0x80000000;
const GENERIC_WRITE: DWORD = 0x40000000;
const OPEN_EXISTING: DWORD = 3;
const FILE_SHARE_READ: DWORD = 1;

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
    name: [260]u16,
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
    name: [260]u8,
    short_name: [14]u8,
};

extern "kernel32" fn CreateFileW(name: [*:0]const u16, access: DWORD, share: DWORD, security: ?*anyopaque, disposition: DWORD, flags: DWORD, template: ?HANDLE) callconv(.winapi) HANDLE;
extern "kernel32" fn CreateFileA(name: [*:0]const u8, access: DWORD, share: DWORD, security: ?*anyopaque, disposition: DWORD, flags: DWORD, template: ?HANDLE) callconv(.winapi) HANDLE;
extern "kernel32" fn ReadFile(file: HANDLE, buffer: [*]u8, len: DWORD, read: *DWORD, overlapped: ?*anyopaque) callconv(.winapi) BOOL;
extern "kernel32" fn WriteFile(file: HANDLE, buffer: [*]const u8, len: DWORD, written: ?*DWORD, overlapped: ?*anyopaque) callconv(.winapi) BOOL;
extern "kernel32" fn CloseHandle(handle: HANDLE) callconv(.winapi) BOOL;
extern "kernel32" fn GetFileAttributesW(name: [*:0]const u16) callconv(.winapi) DWORD;
extern "kernel32" fn GetFileAttributesA(name: [*:0]const u8) callconv(.winapi) DWORD;
extern "kernel32" fn GetFileAttributesExW(name: [*:0]const u16, level: u32, info: *WIN32_FILE_ATTRIBUTE_DATA) callconv(.winapi) BOOL;
extern "kernel32" fn GetFileAttributesExA(name: [*:0]const u8, level: u32, info: *WIN32_FILE_ATTRIBUTE_DATA) callconv(.winapi) BOOL;
extern "kernel32" fn FindFirstFileW(pattern: [*:0]const u16, data: *WIN32_FIND_DATAW) callconv(.winapi) HANDLE;
extern "kernel32" fn FindNextFileW(handle: HANDLE, data: *WIN32_FIND_DATAW) callconv(.winapi) BOOL;
extern "kernel32" fn FindFirstFileA(pattern: [*:0]const u8, data: *WIN32_FIND_DATAA) callconv(.winapi) HANDLE;
extern "kernel32" fn FindNextFileA(handle: HANDLE, data: *WIN32_FIND_DATAA) callconv(.winapi) BOOL;
extern "kernel32" fn FindClose(handle: HANDLE) callconv(.winapi) BOOL;
extern "kernel32" fn GetCommandLineW() callconv(.winapi) [*:0]const u16;
extern "shell32" fn CommandLineToArgvW(cmd: [*:0]const u16, num_args: *i32) callconv(.winapi) ?[*][*:0]u16;
extern "kernel32" fn LocalFree(ptr: ?*anyopaque) callconv(.winapi) ?*anyopaque;
extern "kernel32" fn WideCharToMultiByte(code_page: u32, flags: u32, src: [*]const u16, src_len: i32, dst: ?[*]u8, dst_len: i32, default_char: ?*const u8, used_default: ?*BOOL) callconv(.winapi) i32;
extern "kernel32" fn ExitProcess(code: u32) callconv(.winapi) noreturn;

fn fail(msg: []const u8) noreturn {
    std.debug.print("FAIL: {s}\n", .{msg});
    ExitProcess(1);
}

fn readAllW(a: std.mem.Allocator, path_utf8: []const u8) ?[]u8 {
    const w = std.unicode.utf8ToUtf16LeAllocZ(a, path_utf8) catch return null;
    defer a.free(w);
    const h = CreateFileW(w.ptr, GENERIC_READ, FILE_SHARE_READ, null, OPEN_EXISTING, 0x80, null);
    if (h == INVALID_HANDLE) return null;
    defer _ = CloseHandle(h);
    var buf: [4096]u8 = undefined;
    var read: DWORD = 0;
    if (ReadFile(h, &buf, buf.len, &read, null) == 0) return null;
    return a.dupe(u8, buf[0..read]) catch null;
}

fn readAllA(a: std.mem.Allocator, path_utf8: []const u8) ?[]u8 {
    const z = a.dupeZ(u8, path_utf8) catch return null;
    defer a.free(z);
    const h = CreateFileA(z.ptr, GENERIC_READ, FILE_SHARE_READ, null, OPEN_EXISTING, 0x80, null);
    if (h == INVALID_HANDLE) return null;
    defer _ = CloseHandle(h);
    var buf: [4096]u8 = undefined;
    var read: DWORD = 0;
    if (ReadFile(h, &buf, buf.len, &read, null) == 0) return null;
    return a.dupe(u8, buf[0..read]) catch null;
}

fn expectContains(haystack: []const u8, needle: []const u8, label: []const u8) void {
    if (std.mem.indexOf(u8, haystack, needle) == null) {
        std.debug.print("FAIL [{s}]: expected to find '{s}' in '{s}'\n", .{ label, needle, haystack });
        ExitProcess(1);
    }
}

pub fn main() void {
    const a = std.heap.page_allocator;
    var argc: i32 = 0;
    const argv = CommandLineToArgvW(GetCommandLineW(), &argc) orelse fail("CommandLineToArgvW failed");
    defer _ = LocalFree(@ptrCast(argv));
    if (argc < 2) fail("usage: modloader_test_harness <game_root>");

    var root_buf: [1024]u8 = undefined;
    var wlen: usize = 0;
    while (argv[1][wlen] != 0) : (wlen += 1) {}
    const ulen = WideCharToMultiByte(65001, 0, argv[1], @intCast(wlen), &root_buf, root_buf.len, null, null);
    if (ulen <= 0) fail("failed to decode game root");
    const root = root_buf[0..@intCast(ulen)];

    // 1. CreateFileW on overridden INI (mixed case + forward slashes).
    const ini_path = std.fmt.allocPrint(a, "{s}/chaosgame/CONFIG/defaultengine.ini", .{root}) catch fail("oom");
    const ini_data = readAllW(a, ini_path) orelse fail("CreateFileW failed on DefaultEngine.ini");
    expectContains(ini_data, "MODDED_VALUE=999", "CreateFileW INI override");

    // 2. CreateFileA on overridden UPK.
    const upk_path = std.fmt.allocPrint(a, "{s}\\ChaosGame\\CookedPCConsole\\Existing.upk", .{root}) catch fail("oom");
    const upk_data = readAllA(a, upk_path) orelse fail("CreateFileA failed on Existing.upk");
    expectContains(upk_data, "MODDED_UPK_CONTENT_LONGER_PAYLOAD", "CreateFileA UPK override");

    // 3. CreateFileW on relative dot-dot path.
    const dotdot_path = std.fmt.allocPrint(a, "{s}\\ChaosGame\\Config\\..\\CookedPCConsole\\Existing.upk", .{root}) catch fail("oom");
    const dotdot_data = readAllW(a, dotdot_path) orelse fail("CreateFileW failed on dotdot Existing.upk");
    expectContains(dotdot_data, "MODDED_UPK_CONTENT_LONGER_PAYLOAD", "CreateFileW dotdot override");

    // 4. Virtual brand-new file (does not exist on disk in game root).
    const virt_path = std.fmt.allocPrint(a, "{s}\\ChaosGame\\CookedPCConsole\\VirtualAdd.upk", .{root}) catch fail("oom");
    const virt_data = readAllW(a, virt_path) orelse fail("CreateFileW failed on VirtualAdd.upk");
    expectContains(virt_data, "VIRTUAL_NEW_FILE_BYTES", "CreateFileW virtual new file");

    // 5. GetFileAttributesW/A and ExW/A for overridden file & synthetic virtual directory.
    const vdir_path = std.fmt.allocPrint(a, "{s}\\ChaosGame\\VirtualDir", .{root}) catch fail("oom");
    const vdir_w = std.unicode.utf8ToUtf16LeAllocZ(a, vdir_path) catch fail("oom");
    const vdir_attrs = GetFileAttributesW(vdir_w.ptr);
    if (vdir_attrs == INVALID_FILE_ATTRIBUTES or (vdir_attrs & FILE_ATTRIBUTE_DIRECTORY) == 0) {
        fail("GetFileAttributesW did not report virtual directory");
    }
    const vdir_a = a.dupeZ(u8, vdir_path) catch fail("oom");
    const vdir_attrs_a = GetFileAttributesA(vdir_a.ptr);
    if (vdir_attrs_a == INVALID_FILE_ATTRIBUTES or (vdir_attrs_a & FILE_ATTRIBUTE_DIRECTORY) == 0) {
        fail("GetFileAttributesA did not report virtual directory");
    }

    const upk_w = std.unicode.utf8ToUtf16LeAllocZ(a, upk_path) catch fail("oom");
    var attr_ex_w: WIN32_FILE_ATTRIBUTE_DATA = undefined;
    if (GetFileAttributesExW(upk_w.ptr, 0, &attr_ex_w) == 0) fail("GetFileAttributesExW failed");
    if (attr_ex_w.size_low != upk_data.len) fail("GetFileAttributesExW returned wrong size for overridden file");

    const upk_a = a.dupeZ(u8, upk_path) catch fail("oom");
    var attr_ex_a: WIN32_FILE_ATTRIBUTE_DATA = undefined;
    if (GetFileAttributesExA(upk_a.ptr, 0, &attr_ex_a) == 0) fail("GetFileAttributesExA failed");
    if (attr_ex_a.size_low != upk_data.len) fail("GetFileAttributesExA returned wrong size for overridden file");

    // 6. FindFirstFileW / FindNextFileW wildcard enumeration: Existing.upk once with modded size, VirtualAdd.upk present.
    const pattern = std.fmt.allocPrint(a, "{s}\\ChaosGame\\CookedPCConsole\\*.upk", .{root}) catch fail("oom");
    const pat_w = std.unicode.utf8ToUtf16LeAllocZ(a, pattern) catch fail("oom");
    var fd: WIN32_FIND_DATAW = undefined;
    const hfind = FindFirstFileW(pat_w.ptr, &fd);
    if (hfind == INVALID_HANDLE) fail("FindFirstFileW failed on *.upk");
    defer _ = FindClose(hfind);

    var existing_count: u32 = 0;
    var virtual_count: u32 = 0;
    while (true) {
        var name_buf: [260]u8 = undefined;
        var nlen: usize = 0;
        while (nlen < 260 and fd.name[nlen] != 0) : (nlen += 1) {}
        const nl = WideCharToMultiByte(65001, 0, &fd.name, @intCast(nlen), &name_buf, name_buf.len, null, null);
        const name = name_buf[0..@intCast(@max(nl, 0))];
        if (std.ascii.eqlIgnoreCase(name, "Existing.upk")) {
            existing_count += 1;
            if (fd.size_low != upk_data.len) fail("FindFirstFileW returned stale size for Existing.upk");
        } else if (std.ascii.eqlIgnoreCase(name, "VirtualAdd.upk")) {
            virtual_count += 1;
        }
        if (FindNextFileW(hfind, &fd) == 0) break;
    }
    if (existing_count != 1) fail("FindFirstFileW did not yield Existing.upk exactly once");
    if (virtual_count != 1) fail("FindFirstFileW did not yield VirtualAdd.upk");

    // 7. FindFirstFileA on purely virtual subdirectory.
    const vpat = std.fmt.allocPrint(a, "{s}\\ChaosGame\\VirtualDir\\*", .{root}) catch fail("oom");
    const vpat_a = a.dupeZ(u8, vpat) catch fail("oom");
    var fda: WIN32_FIND_DATAA = undefined;
    const hv = FindFirstFileA(vpat_a.ptr, &fda);
    if (hv == INVALID_HANDLE) fail("FindFirstFileA failed on virtual dir");
    defer _ = FindClose(hv);
    var saw_nested = false;
    while (true) {
        const name = std.mem.sliceTo(&fda.name, 0);
        if (std.ascii.eqlIgnoreCase(name, "Nested.bin")) saw_nested = true;
        if (FindNextFileA(hv, &fda) == 0) break;
    }
    if (!saw_nested) fail("FindFirstFileA did not yield Nested.bin in virtual dir");

    // 8. Write protection: writing to a store-backed file must not modify the store copy.
    const ro_path = std.fmt.allocPrint(a, "{s}\\ChaosGame\\CookedPCConsole\\ReadOnlyStore.upk", .{root}) catch fail("oom");
    const ro_w = std.unicode.utf8ToUtf16LeAllocZ(a, ro_path) catch fail("oom");
    const hw = CreateFileW(ro_w.ptr, GENERIC_WRITE, FILE_SHARE_READ, null, OPEN_EXISTING, 0x80, null);
    if (hw != INVALID_HANDLE) {
        const payload = "OVERWRITE_ATTEMPT";
        _ = WriteFile(hw, payload.ptr, payload.len, null, null);
        _ = CloseHandle(hw);
    }
    const ro_after = readAllW(a, ro_path) orelse fail("ReadOnlyStore.upk missing after write attempt");
    expectContains(ro_after, "IMMUTABLE_STORE_DATA", "Write protection on store file");

    std.debug.print("PASS: all modloader Win32 hook checks succeeded\n", .{});
    ExitProcess(0);
}
