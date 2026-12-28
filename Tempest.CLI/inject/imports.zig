//! Points the imports of a module at mods' DLLs, under Wine. Called when a module is mapped but its
//! imports are not read yet, before the modloader's hooks are there to redirect a file. An import may
//! name a full path, so only the name changes, in the process and never on disk.
//! `Launcher/ImportRedirect.cs` is the same for native Windows.

const std = @import("std");
const builtin = @import("builtin");
const windows = std.os.windows;

pub const Redirect = struct { name: []const u8, target: []const u8 };

const max_imports = 1024;
const MEM_COMMIT_RESERVE = 0x3000;
const MEM_FREE = 0x10000;
const PAGE_READWRITE = 0x04;

const MEMORY_BASIC_INFORMATION = extern struct {
    BaseAddress: usize,
    AllocationBase: usize,
    AllocationProtect: u32,
    PartitionId: u16,
    RegionSize: usize,
    State: u32,
    Protect: u32,
    Type: u32,
};

extern "kernel32" fn ReadProcessMemory(process: windows.HANDLE, address: usize, buffer: *anyopaque, size: usize, read: ?*usize) callconv(.winapi) windows.BOOL;
extern "kernel32" fn WriteProcessMemory(process: windows.HANDLE, address: usize, buffer: *const anyopaque, size: usize, written: ?*usize) callconv(.winapi) windows.BOOL;
extern "kernel32" fn VirtualProtectEx(process: windows.HANDLE, address: usize, size: usize, protect: u32, old: *u32) callconv(.winapi) windows.BOOL;
extern "kernel32" fn VirtualAllocEx(process: windows.HANDLE, address: usize, size: usize, kind: u32, protect: u32) callconv(.winapi) usize;
extern "kernel32" fn VirtualQueryEx(process: windows.HANDLE, address: usize, info: *MEMORY_BASIC_INFORMATION, size: usize) callconv(.winapi) usize;

extern "kernel32" fn GetEnvironmentVariableW(name: [*:0]const u16, buffer: ?[*]u16, size: u32) callconv(.winapi) u32;
extern "kernel32" fn SetEnvironmentVariableW(name: [*:0]const u16, value: [*:0]const u16) callconv(.winapi) windows.BOOL;

/// Puts the folders of mods' DLLs in PATH. A mod's DLL can forward its functions to one that only the mod
/// has: no import names that one for `redirect` to change, but it is looked for in PATH.
pub fn addToPath(allocator: std.mem.Allocator, dlls: []const Redirect) !void {
    if (dlls.len == 0) return;
    const name = std.unicode.utf8ToUtf16LeStringLiteral("PATH");
    var value: std.ArrayList(u16) = .empty;
    for (dlls, 0..) |dll, i| {
        const folder = std.fs.path.dirnameWindows(dll.target) orelse continue;
        const seen = for (dlls[0..i]) |other| {
            if (std.mem.eql(u8, folder, std.fs.path.dirnameWindows(other.target) orelse "")) break true;
        } else false;
        if (seen) continue;
        try value.appendSlice(allocator, try std.unicode.utf8ToUtf16LeAlloc(allocator, folder));
        try value.append(allocator, ';');
    }
    const size = GetEnvironmentVariableW(name, null, 0);
    if (size > 0) {
        const old = try value.addManyAsSlice(allocator, size);
        value.items.len -= size - GetEnvironmentVariableW(name, old.ptr, size);
    }
    try value.append(allocator, 0);
    _ = SetEnvironmentVariableW(name, value.items[0 .. value.items.len - 1 :0].ptr);
}

pub fn redirect(process: windows.HANDLE, image: ?*anyopaque, dlls: []const Redirect) void {
    if (dlls.len == 0) return;
    const module = @intFromPtr(image orelse return);
    const optional = module + (readU32(process, module + 0x3C) orelse return) + 24;
    const magic = (readU32(process, optional) orelse return) & 0xFFFF;
    // The second data directory lists the imports.
    const directory = optional + 8 + @as(usize, if (magic == 0x20B) 112 else 96);
    const imports = readU32(process, directory) orelse return;
    if (imports == 0) return;

    for (0..max_imports) |i| {
        const name_field = module + imports + i * 20 + 12;
        const name_rva = readU32(process, name_field) orelse return;
        if (name_rva == 0) return;
        var buf: [260]u8 = undefined;
        const name = readName(process, module +% name_rva, &buf) orelse continue;
        for (dlls) |dll| {
            if (!std.ascii.eqlIgnoreCase(dll.name, name)) continue;
            if (pointAt(process, module, name_field, dll.target)) {
                std.debug.print("[inject] {s}: loading {s}\n", .{ name, dll.target });
            } else {
                std.debug.print("Warning: a mod's {s} will not load: could not point the game at {s}\n", .{ name, dll.target });
            }
            break;
        }
    }
}

fn pointAt(process: windows.HANDLE, module: usize, name_field: usize, target: []const u8) bool {
    // Wine takes import names as ASCII. Leaving the game's own DLL beats a path that cannot load.
    for (target) |c| if (c >= 0x80) return false;
    const remote = allocateAbove(process, module, target.len + 1);
    // Fresh memory is zeroed, which ends the name.
    if (remote == 0 or WriteProcessMemory(process, remote, target.ptr, target.len, null) == .FALSE) return false;

    const rva: u32 = @truncate(remote -% module);
    var old: u32 = 0;
    if (VirtualProtectEx(process, name_field, 4, PAGE_READWRITE, &old) == .FALSE) return false;
    const written = WriteProcessMemory(process, name_field, &rva, 4, null) != .FALSE;
    _ = VirtualProtectEx(process, name_field, 4, old, &old);
    return written;
}

/// Memory an import can name: it has 32 bits, counted up from the module (and wrapping around in a 32-bit process).
fn allocateAbove(process: windows.HANDLE, module: usize, size: usize) usize {
    if (builtin.cpu.arch != .x86_64) return VirtualAllocEx(process, 0, size, MEM_COMMIT_RESERVE, PAGE_READWRITE);

    const end = module + std.math.maxInt(u32) - size;
    var address = module;
    var info: MEMORY_BASIC_INFORMATION = undefined;
    while (address < end and VirtualQueryEx(process, address, &info, @sizeOf(MEMORY_BASIC_INFORMATION)) != 0) {
        const next = info.BaseAddress + info.RegionSize;
        const start = std.mem.alignForward(usize, info.BaseAddress, 0x10000);
        if (info.State == MEM_FREE and start < end and start + size <= next) {
            const memory = VirtualAllocEx(process, start, size, MEM_COMMIT_RESERVE, PAGE_READWRITE);
            if (memory != 0) return memory;
        }
        if (next <= address) break;
        address = next;
    }
    return 0;
}

fn readName(process: windows.HANDLE, address: usize, buf: []u8) ?[]const u8 {
    // Byte by byte: the name may be the last thing on a readable page.
    for (buf, 0..) |*c, i| {
        if (ReadProcessMemory(process, address + i, c, 1, null) == .FALSE) return null;
        if (c.* == 0) return buf[0..i];
    }
    return null;
}

fn readU32(process: windows.HANDLE, address: usize) ?u32 {
    var value: u32 = 0;
    if (ReadProcessMemory(process, address, &value, 4, null) == .FALSE) return null;
    return value;
}
