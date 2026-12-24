//! Writes the SHA-1 of files a mod replaced over the ones a running game expects: what
//! Launcher/PackageHashes.cs does itself on Windows, from inside the game's Wine prefix.

const std = @import("std");
const windows = std.os.windows;

const HANDLE = windows.HANDLE;
const BOOL = windows.BOOL;
const DWORD = windows.DWORD;

const PROCESS_VM_OPERATION = 0x0008;
const PROCESS_VM_READ = 0x0010;
const PROCESS_VM_WRITE = 0x0020;
const PROCESS_QUERY_INFORMATION = 0x0400;
const PAGE_READWRITE = 0x04;
const FILE_SHARE_ALL = 0x7;
const OPEN_EXISTING = 3;

const hash_length = 20;

const ProcessBasicInformation = extern struct {
    exit_status: usize,
    peb: usize,
    affinity_mask: usize,
    base_priority: usize,
    pid: usize,
    parent_pid: usize,
};

const FileInformation = extern struct {
    attributes: DWORD,
    times: [6]DWORD,
    volume: DWORD,
    size_high: DWORD,
    size_low: DWORD,
    links: DWORD,
    index_high: DWORD,
    index_low: DWORD,
};

extern "kernel32" fn K32EnumProcesses(pids: [*]DWORD, size: DWORD, needed: *DWORD) callconv(.winapi) BOOL;
extern "kernel32" fn OpenProcess(access: DWORD, inherit: BOOL, pid: DWORD) callconv(.winapi) ?HANDLE;
extern "kernel32" fn QueryFullProcessImageNameW(process: HANDLE, flags: DWORD, name: [*]u16, size: *DWORD) callconv(.winapi) BOOL;
extern "kernel32" fn CreateFileW(name: [*:0]const u16, access: DWORD, share: DWORD, security: ?*anyopaque, disposition: DWORD, flags: DWORD, template: ?HANDLE) callconv(.winapi) HANDLE;
extern "kernel32" fn GetFileInformationByHandle(file: HANDLE, info: *FileInformation) callconv(.winapi) BOOL;
extern "kernel32" fn ReadProcessMemory(process: HANDLE, address: usize, buffer: *anyopaque, size: usize, read: ?*usize) callconv(.winapi) BOOL;
extern "kernel32" fn WriteProcessMemory(process: HANDLE, address: usize, buffer: *const anyopaque, size: usize, written: ?*usize) callconv(.winapi) BOOL;
extern "kernel32" fn VirtualProtectEx(process: HANDLE, address: usize, size: usize, protect: DWORD, old: *DWORD) callconv(.winapi) BOOL;
extern "kernel32" fn GetLastError() callconv(.winapi) DWORD;
extern "kernel32" fn CloseHandle(handle: HANDLE) callconv(.winapi) BOOL;
extern "ntdll" fn NtQueryInformationProcess(process: HANDLE, class: c_int, info: *anyopaque, size: DWORD, returned: ?*DWORD) callconv(.winapi) i32;

/// The process exit code; PackageHashes.cs reads it.
pub const Result = enum(u8) {
    /// At least one game was changed.
    written = 0,
    failed = 1,
    /// No process runs this exe, or its image is not mapped yet.
    not_running = 2,
    /// Every game running this exe already expects these hashes.
    unchanged = 3,
};

const Entry = struct {
    /// The file name with its terminator, which the table has right before the hash.
    name: [:0]const u8,
    rva: usize,
    hash: [hash_length]u8,
};

/// Writes the entries (name, hexadecimal RVA, hexadecimal SHA-1) into every process running `exe`.
pub fn write(allocator: std.mem.Allocator, exe: []const u8, args: []const [:0]const u8) !Result {
    const entries = try allocator.alloc(Entry, args.len / 3);
    for (entries, 0..) |*entry, i| {
        entry.name = args[i * 3];
        entry.rva = try std.fmt.parseInt(u32, args[i * 3 + 1], 16);
        if (args[i * 3 + 2].len != hash_length * 2) return error.InvalidHash;
        _ = try std.fmt.hexToBytes(&entry.hash, args[i * 3 + 2]);
    }

    const wanted = fileIdentity(try std.unicode.wtf8ToWtf16LeAllocZ(allocator, exe)) orelse {
        std.debug.print("could not open {s} (error {d})\n", .{ exe, GetLastError() });
        return .failed;
    };

    var pids: [4096]DWORD = undefined;
    var size: DWORD = 0;
    if (K32EnumProcesses(&pids, @sizeOf(@TypeOf(pids)), &size) == .FALSE) {
        std.debug.print("could not list the processes (error {d})\n", .{GetLastError()});
        return .failed;
    }

    var result: Result = .not_running;
    for (pids[0 .. size / @sizeOf(DWORD)]) |pid| {
        const process = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_OPERATION | PROCESS_VM_READ | PROCESS_VM_WRITE, .FALSE, pid) orelse continue;
        defer _ = CloseHandle(process);
        var path: [32768]u16 = undefined;
        var length: DWORD = path.len - 1;
        if (QueryFullProcessImageNameW(process, 0, &path, &length) == .FALSE) continue;
        path[length] = 0;
        const identity = fileIdentity(path[0..length :0]) orelse continue;
        if (!std.meta.eql(identity, wanted)) continue;

        switch (try writeProcess(allocator, process, pid, entries)) {
            .failed => return .failed,
            .written => result = .written,
            .unchanged => if (result == .not_running) {
                result = .unchanged;
            },
            .not_running => {},
        }
    }
    return result;
}

fn writeProcess(allocator: std.mem.Allocator, process: HANDLE, pid: DWORD, entries: []const Entry) !Result {
    var info: ProcessBasicInformation = undefined;
    if (NtQueryInformationProcess(process, 0, &info, @sizeOf(ProcessBasicInformation), null) != 0) return .not_running;
    // PEB.ImageBaseAddress; this exe has the bitness of the game.
    var base: usize = 0;
    if (!read(process, info.peb + 2 * @sizeOf(usize), std.mem.asBytes(&base)) or base == 0) return .not_running;

    // Nothing is written unless every entry is where the table of this build has it.
    for (entries) |entry| {
        const name = try allocator.alloc(u8, entry.name.len + 1);
        if (!read(process, base + entry.rva - name.len, name)) return .not_running;
        if (!std.mem.eql(u8, name, entry.name[0 .. entry.name.len + 1])) {
            std.debug.print("PID {d} does not list {s} at 0x{x}\n", .{ pid, entry.name, entry.rva });
            return .failed;
        }
    }

    var result: Result = .unchanged;
    for (entries) |entry| {
        const address = base + entry.rva;
        var current: [hash_length]u8 = undefined;
        if (!read(process, address, &current)) return .not_running;
        if (std.mem.eql(u8, &current, &entry.hash)) continue;

        var old: DWORD = 0;
        if (VirtualProtectEx(process, address, hash_length, PAGE_READWRITE, &old) == .FALSE or
            WriteProcessMemory(process, address, &entry.hash, hash_length, null) == .FALSE)
        {
            std.debug.print("{s}: could not update the SHA-1 in PID {d} (error {d})\n", .{ entry.name, pid, GetLastError() });
            return .failed;
        }
        _ = VirtualProtectEx(process, address, hash_length, old, &old);
        std.debug.print("{s}: the game (PID {d}) now expects {x}\n", .{ entry.name, pid, &entry.hash });
        result = .written;
    }
    return result;
}

fn read(process: HANDLE, address: usize, buffer: []u8) bool {
    var count: usize = 0;
    return ReadProcessMemory(process, address, buffer.ptr, buffer.len, &count) != .FALSE and count == buffer.len;
}

/// Volume and index, which are the same however the path is spelled or linked.
fn fileIdentity(path: [:0]const u16) ?[3]DWORD {
    const file = CreateFileW(path.ptr, 0, FILE_SHARE_ALL, null, OPEN_EXISTING, 0, null);
    if (file == windows.INVALID_HANDLE_VALUE) return null;
    defer _ = CloseHandle(file);
    var info: FileInformation = undefined;
    if (GetFileInformationByHandle(file, &info) == .FALSE) return null;
    return .{ info.volume, info.index_high, info.index_low };
}
