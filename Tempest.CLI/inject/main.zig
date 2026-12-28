const std = @import("std");
const builtin = @import("builtin");
const windows = std.os.windows;
const hashes = @import("hashes.zig");
const imports = @import("imports.zig");

const PROCESS_CREATE_THREAD = 0x0002;
const PROCESS_QUERY_INFORMATION = 0x0400;
const PROCESS_VM_OPERATION = 0x0008;
const PROCESS_VM_WRITE = 0x0020;
const PROCESS_VM_READ = 0x0010;

const MEM_COMMIT = 0x1000;
const MEM_RESERVE = 0x2000;
const PAGE_READWRITE = 0x04;
const PAGE_EXECUTE_READWRITE = 0x40;
const MEM_RELEASE = 0x8000;
const WAIT_OBJECT_0 = 0x00000000;
const WAIT_ABANDONED = 0x00000080;
const WAIT_TIMEOUT = 0x00000102;
const WAIT_FAILED = 0xFFFFFFFF;
const STILL_ACTIVE = 259;

const DEBUG_ONLY_THIS_PROCESS: windows.DWORD = 0x00000002;
const EXCEPTION_DEBUG_EVENT: windows.DWORD = 1;
const CREATE_PROCESS_DEBUG_EVENT: windows.DWORD = 3;
const EXIT_PROCESS_DEBUG_EVENT: windows.DWORD = 5;
const LOAD_DLL_DEBUG_EVENT: windows.DWORD = 6;
const DBG_CONTINUE: windows.DWORD = 0x00010002;
const DBG_EXCEPTION_NOT_HANDLED: windows.DWORD = 0x80010001;
const EXCEPTION_BREAKPOINT: windows.DWORD = 0x80000003;
const STATUS_WX86_BREAKPOINT: windows.DWORD = 0x4000001F;
const INFINITE: windows.DWORD = 0xFFFFFFFF;
const CONTEXT_CONTROL: windows.DWORD = if (builtin.cpu.arch == .x86_64) 0x00100001 else 0x00010001;

const STARTUPINFOW = extern struct {
    cb: windows.DWORD = @sizeOf(STARTUPINFOW),
    lpReserved: ?[*:0]u16 = null,
    lpDesktop: ?[*:0]u16 = null,
    lpTitle: ?[*:0]u16 = null,
    dwX: windows.DWORD = 0,
    dwY: windows.DWORD = 0,
    dwXSize: windows.DWORD = 0,
    dwYSize: windows.DWORD = 0,
    dwXCountChars: windows.DWORD = 0,
    dwYCountChars: windows.DWORD = 0,
    dwFillAttribute: windows.DWORD = 0,
    dwFlags: windows.DWORD = 0,
    wShowWindow: u16 = 0,
    cbReserved2: u16 = 0,
    lpReserved2: ?[*]u8 = null,
    hStdInput: ?windows.HANDLE = null,
    hStdOutput: ?windows.HANDLE = null,
    hStdError: ?windows.HANDLE = null,
};

const PROCESS_INFORMATION = extern struct {
    hProcess: windows.HANDLE,
    hThread: windows.HANDLE,
    dwProcessId: windows.DWORD,
    dwThreadId: windows.DWORD,
};

const EXCEPTION_RECORD = extern struct {
    ExceptionCode: windows.DWORD,
    ExceptionFlags: windows.DWORD,
    ExceptionRecord: ?*EXCEPTION_RECORD,
    ExceptionAddress: ?*anyopaque,
    NumberParameters: windows.DWORD,
    ExceptionInformation: [15]usize,
};

const EXCEPTION_DEBUG_INFO = extern struct {
    ExceptionRecord: EXCEPTION_RECORD,
    dwFirstChance: windows.DWORD,
};

const CREATE_PROCESS_DEBUG_INFO = extern struct {
    hFile: ?windows.HANDLE,
    hProcess: ?windows.HANDLE,
    hThread: ?windows.HANDLE,
    lpBaseOfImage: ?*anyopaque,
    dwDebugInfoFileOffset: windows.DWORD,
    nDebugInfoSize: windows.DWORD,
    lpThreadLocalBase: ?*anyopaque,
    lpStartAddress: ?*anyopaque,
    lpImageName: ?*anyopaque,
    fUnicode: u16,
};

const LOAD_DLL_DEBUG_INFO = extern struct {
    hFile: ?windows.HANDLE,
    lpBaseOfDll: ?*anyopaque,
    dwDebugInfoFileOffset: windows.DWORD,
    nDebugInfoSize: windows.DWORD,
    lpImageName: ?*anyopaque,
    fUnicode: u16,
};

const EXIT_PROCESS_DEBUG_INFO = extern struct {
    dwExitCode: windows.DWORD,
};

const DEBUG_EVENT_UNION = extern union {
    Exception: EXCEPTION_DEBUG_INFO,
    CreateProcessInfo: CREATE_PROCESS_DEBUG_INFO,
    ExitProcess: EXIT_PROCESS_DEBUG_INFO,
    LoadDll: LOAD_DLL_DEBUG_INFO,
    raw: [160]u8,
};

const DEBUG_EVENT = extern struct {
    dwDebugEventCode: windows.DWORD,
    dwProcessId: windows.DWORD,
    dwThreadId: windows.DWORD,
    u: DEBUG_EVENT_UNION,
};

extern "kernel32" fn OpenProcess(dwDesiredAccess: windows.DWORD, bInheritHandle: windows.BOOL, dwProcessId: windows.DWORD) callconv(.winapi) ?windows.HANDLE;
extern "kernel32" fn VirtualAllocEx(hProcess: windows.HANDLE, lpAddress: ?*anyopaque, dwSize: windows.SIZE_T, flAllocationType: windows.DWORD, flProtect: windows.DWORD) callconv(.winapi) ?*anyopaque;
extern "kernel32" fn VirtualProtectEx(hProcess: windows.HANDLE, lpAddress: *anyopaque, dwSize: windows.SIZE_T, flNewProtect: windows.DWORD, lpflOldProtect: *windows.DWORD) callconv(.winapi) windows.BOOL;
extern "kernel32" fn ReadProcessMemory(hProcess: windows.HANDLE, lpBaseAddress: *const anyopaque, lpBuffer: *anyopaque, nSize: windows.SIZE_T, lpNumberOfBytesRead: ?*windows.SIZE_T) callconv(.winapi) windows.BOOL;
extern "kernel32" fn WriteProcessMemory(hProcess: windows.HANDLE, lpBaseAddress: *anyopaque, lpBuffer: *const anyopaque, nSize: windows.SIZE_T, lpNumberOfBytesWritten: ?*windows.SIZE_T) callconv(.winapi) windows.BOOL;
extern "kernel32" fn FlushInstructionCache(hProcess: windows.HANDLE, lpBaseAddress: ?*const anyopaque, dwSize: windows.SIZE_T) callconv(.winapi) windows.BOOL;
extern "kernel32" fn GetProcAddress(hModule: windows.HMODULE, lpProcName: [*:0]const u8) callconv(.winapi) ?*anyopaque;
extern "kernel32" fn GetModuleHandleA(lpModuleName: ?[*:0]const u8) callconv(.winapi) ?windows.HMODULE;
extern "kernel32" fn CreateRemoteThread(hProcess: windows.HANDLE, lpThreadAttributes: ?*anyopaque, dwStackSize: windows.SIZE_T, lpStartAddress: *anyopaque, lpParameter: ?*anyopaque, dwCreationFlags: windows.DWORD, lpThreadId: ?*windows.DWORD) callconv(.winapi) ?windows.HANDLE;
extern "kernel32" fn VirtualFreeEx(hProcess: windows.HANDLE, lpAddress: *anyopaque, dwSize: windows.SIZE_T, dwFreeType: windows.DWORD) callconv(.winapi) windows.BOOL;
extern "kernel32" fn GetLastError() callconv(.winapi) windows.DWORD;
extern "kernel32" fn WaitForSingleObject(hHandle: windows.HANDLE, dwMilliseconds: windows.DWORD) callconv(.winapi) windows.DWORD;
extern "kernel32" fn GetExitCodeThread(hThread: windows.HANDLE, lpExitCode: *windows.DWORD) callconv(.winapi) windows.BOOL;
extern "kernel32" fn GetExitCodeProcess(hProcess: windows.HANDLE, lpExitCode: *windows.DWORD) callconv(.winapi) windows.BOOL;
extern "kernel32" fn CloseHandle(hObject: windows.HANDLE) callconv(.winapi) windows.BOOL;
extern "kernel32" fn CreateProcessW(
    lpApplicationName: ?[*:0]const u16,
    lpCommandLine: ?[*:0]u16,
    lpProcessAttributes: ?*anyopaque,
    lpThreadAttributes: ?*anyopaque,
    bInheritHandles: windows.BOOL,
    dwCreationFlags: windows.DWORD,
    lpEnvironment: ?*anyopaque,
    lpCurrentDirectory: ?[*:0]const u16,
    lpStartupInfo: *const STARTUPINFOW,
    lpProcessInformation: *PROCESS_INFORMATION,
) callconv(.winapi) windows.BOOL;
extern "kernel32" fn WaitForDebugEvent(lpDebugEvent: *DEBUG_EVENT, dwMilliseconds: windows.DWORD) callconv(.winapi) windows.BOOL;
extern "kernel32" fn ContinueDebugEvent(dwProcessId: windows.DWORD, dwThreadId: windows.DWORD, dwContinueStatus: windows.DWORD) callconv(.winapi) windows.BOOL;
extern "kernel32" fn DebugSetProcessKillOnExit(killOnExit: windows.BOOL) callconv(.winapi) windows.BOOL;
extern "kernel32" fn DebugActiveProcessStop(dwProcessId: windows.DWORD) callconv(.winapi) windows.BOOL;
extern "kernel32" fn SuspendThread(hThread: windows.HANDLE) callconv(.winapi) windows.DWORD;
extern "kernel32" fn ResumeThread(hThread: windows.HANDLE) callconv(.winapi) windows.DWORD;
extern "kernel32" fn GetThreadContext(hThread: windows.HANDLE, lpContext: *anyopaque) callconv(.winapi) windows.BOOL;
extern "kernel32" fn SetThreadContext(hThread: windows.HANDLE, lpContext: *const anyopaque) callconv(.winapi) windows.BOOL;

fn patchByte(process: windows.HANDLE, addr: *anyopaque, byte: u8) bool {
    var old_protect: windows.DWORD = 0;
    if (VirtualProtectEx(process, addr, 1, PAGE_EXECUTE_READWRITE, &old_protect) == .FALSE) {
        std.debug.print("Error: VirtualProtectEx failed at 0x{x} (Error: {d})\n", .{ @intFromPtr(addr), GetLastError() });
        return false;
    }
    const b = [1]u8{byte};
    const ok = WriteProcessMemory(process, addr, &b, 1, null) != .FALSE;
    _ = VirtualProtectEx(process, addr, 1, old_protect, &old_protect);
    _ = FlushInstructionCache(process, addr, 1);
    return ok;
}

fn rewindIpByOne(thread: windows.HANDLE) bool {
    // 16-byte aligned buffer large enough for both x86 (716 bytes) and x86_64 (1232 bytes) CONTEXT.
    var ctx: [1280]u8 align(16) = std.mem.zeroes([1280]u8);
    if (builtin.cpu.arch == .x86_64) {
        std.mem.writeInt(u32, ctx[0x30..0x34], CONTEXT_CONTROL, .little);
        if (GetThreadContext(thread, &ctx) == .FALSE) return false;
        const rip = std.mem.readInt(u64, ctx[0xF8..0x100], .little);
        std.mem.writeInt(u64, ctx[0xF8..0x100], rip - 1, .little);
        return SetThreadContext(thread, &ctx) != .FALSE;
    } else {
        std.mem.writeInt(u32, ctx[0x00..0x04], CONTEXT_CONTROL, .little);
        if (GetThreadContext(thread, &ctx) == .FALSE) return false;
        const eip = std.mem.readInt(u32, ctx[0xB8..0xBC], .little);
        std.mem.writeInt(u32, ctx[0xB8..0xBC], eip - 1, .little);
        return SetThreadContext(thread, &ctx) != .FALSE;
    }
}

fn injectDllW(allocator: std.mem.Allocator, process_handle: windows.HANDLE, dll_path: []const u8) !void {
    const kernel32 = GetModuleHandleA("kernel32.dll") orelse return error.Kernel32Missing;
    const loadlibrary_addr = GetProcAddress(kernel32, "LoadLibraryW") orelse return error.LoadLibraryMissing;
    const dll_w = try std.unicode.utf8ToUtf16LeAllocZ(allocator, dll_path);
    const byte_len = (dll_w.len + 1) * @sizeOf(u16);
    const remote_memory = VirtualAllocEx(
        process_handle,
        null,
        byte_len,
        MEM_COMMIT | MEM_RESERVE,
        PAGE_READWRITE,
    ) orelse {
        std.debug.print("Error: VirtualAllocEx failed (Error: {d})\n", .{GetLastError()});
        return error.RemoteAllocFailed;
    };
    defer _ = VirtualFreeEx(process_handle, remote_memory, 0, MEM_RELEASE);

    if (WriteProcessMemory(process_handle, remote_memory, dll_w.ptr, byte_len, null) == .FALSE) {
        std.debug.print("Error: WriteProcessMemory failed (Error: {d})\n", .{GetLastError()});
        return error.RemoteWriteFailed;
    }

    const thread_handle = CreateRemoteThread(
        process_handle,
        null,
        0,
        loadlibrary_addr,
        remote_memory,
        0,
        null,
    ) orelse {
        std.debug.print("Error: CreateRemoteThread failed (Error: {d})\n", .{GetLastError()});
        return error.RemoteThreadFailed;
    };
    defer _ = CloseHandle(thread_handle);

    const wait_result = WaitForSingleObject(thread_handle, INFINITE);
    if (wait_result != WAIT_OBJECT_0) {
        std.debug.print("Error: WaitForSingleObject on remote thread failed ({d}, err {d})\n", .{ wait_result, GetLastError() });
        return error.RemoteWaitFailed;
    }

    var exit_code: windows.DWORD = 0;
    if (GetExitCodeThread(thread_handle, &exit_code) == .FALSE or exit_code == 0 or exit_code == STILL_ACTIVE) {
        std.debug.print("Error: Remote LoadLibraryW failed for {s} (exit code: 0x{x})\n", .{ dll_path, exit_code });
        return error.LoadLibraryFailed;
    }
    std.debug.print("[launch-inject] loaded {s} (module handle: 0x{x})\n", .{ dll_path, exit_code });
}

fn appendQuotedArg(out: *std.ArrayList(u8), allocator: std.mem.Allocator, arg: []const u8) !void {
    const needs_quotes = arg.len == 0 or std.mem.indexOfAny(u8, arg, " \t\"") != null;
    if (!needs_quotes) {
        try out.appendSlice(allocator, arg);
        return;
    }
    try out.append(allocator, '"');
    var backslashes: usize = 0;
    for (arg) |c| {
        if (c == '\\') {
            backslashes += 1;
        } else if (c == '"') {
            try out.appendNTimes(allocator, '\\', backslashes * 2 + 1);
            try out.append(allocator, '"');
            backslashes = 0;
        } else {
            if (backslashes > 0) try out.appendNTimes(allocator, '\\', backslashes);
            try out.append(allocator, c);
            backslashes = 0;
        }
    }
    if (backslashes > 0) try out.appendNTimes(allocator, '\\', backslashes * 2);
    try out.append(allocator, '"');
}

fn launchWithDlls(allocator: std.mem.Allocator, args: []const []const u8) !u8 {
    var dlls: std.ArrayList([]const u8) = .empty;
    var mod_dlls: std.ArrayList(imports.Redirect) = .empty;
    var i: usize = 0;
    while (i < args.len) : (i += 1) {
        if (std.mem.eql(u8, args[i], "--")) {
            i += 1;
            break;
        } else if (std.mem.eql(u8, args[i], "--launch")) {
            if (i + 1 >= args.len) {
                std.debug.print("Error: --launch expects a DLL path\n", .{});
                return 1;
            }
            i += 1;
            try dlls.append(allocator, args[i]);
        } else if (std.mem.eql(u8, args[i], "--import")) {
            if (i + 2 >= args.len) {
                std.debug.print("Error: --import expects a DLL name and a path\n", .{});
                return 1;
            }
            try mod_dlls.append(allocator, .{ .name = args[i + 1], .target = args[i + 2] });
            i += 2;
        } else {
            try dlls.append(allocator, args[i]);
        }
    }
    if (i >= args.len) {
        std.debug.print("Usage: --launch <dll_path> [--launch <dll_path>...] [--import <name> <path>...] -- <exe_path> [args...]\n", .{});
        return 1;
    }

    const exe_path = args[i];
    const exe_w = try std.unicode.utf8ToUtf16LeAllocZ(allocator, exe_path);

    var cmdline: std.ArrayList(u8) = .empty;
    for (args[i..], 0..) |a, idx| {
        if (idx > 0) try cmdline.append(allocator, ' ');
        try appendQuotedArg(&cmdline, allocator, a);
    }
    const cmdline_w = try std.unicode.utf8ToUtf16LeAllocZ(allocator, cmdline.items);

    const cwd_w: ?[:0]u16 = blk: {
        if (std.mem.lastIndexOfAny(u8, exe_path, "\\/")) |sep| {
            if (sep > 0) break :blk try std.unicode.utf8ToUtf16LeAllocZ(allocator, exe_path[0..sep]);
        }
        break :blk null;
    };

    // The game inherits it.
    try imports.addToPath(allocator, mod_dlls.items);

    var si: STARTUPINFOW = .{};
    var pi: PROCESS_INFORMATION = undefined;
    if (CreateProcessW(
        exe_w.ptr,
        cmdline_w.ptr,
        null,
        null,
        windows.BOOL.FALSE,
        DEBUG_ONLY_THIS_PROCESS,
        null,
        if (cwd_w) |c| c.ptr else null,
        &si,
        &pi,
    ) == .FALSE) {
        std.debug.print("Error: CreateProcessW failed for {s} (Error: {d})\n", .{ exe_path, GetLastError() });
        return 1;
    }
    defer _ = CloseHandle(pi.hThread);
    defer _ = CloseHandle(pi.hProcess);

    _ = DebugSetProcessKillOnExit(windows.BOOL.FALSE);

    // Wait for the executable's entry point (after LdrInitializeThunk releases the loader lock!)
    // by placing a one-byte 0xCC (INT 3) breakpoint at lpStartAddress.
    var entry_point: ?*anyopaque = null;
    var orig_byte: u8 = 0;
    var bp_set = false;
    var detached = false;
    var ev: DEBUG_EVENT = undefined;

    while (WaitForDebugEvent(&ev, INFINITE) != .FALSE) {
        var status: windows.DWORD = DBG_CONTINUE;
        switch (ev.dwDebugEventCode) {
            CREATE_PROCESS_DEBUG_EVENT => {
                if (ev.u.CreateProcessInfo.hFile) |hf| _ = CloseHandle(hf);
                imports.redirect(pi.hProcess, ev.u.CreateProcessInfo.lpBaseOfImage, mod_dlls.items);
                entry_point = ev.u.CreateProcessInfo.lpStartAddress;
                if (entry_point) |ep| {
                    var read: windows.SIZE_T = 0;
                    if (ReadProcessMemory(pi.hProcess, ep, &orig_byte, 1, &read) != .FALSE and read == 1) {
                        bp_set = patchByte(pi.hProcess, ep, 0xCC);
                    }
                }
            },
            LOAD_DLL_DEBUG_EVENT => {
                if (ev.u.LoadDll.hFile) |hf| _ = CloseHandle(hf);
                imports.redirect(pi.hProcess, ev.u.LoadDll.lpBaseOfDll, mod_dlls.items);
            },
            EXCEPTION_DEBUG_EVENT => {
                const exc_code = ev.u.Exception.ExceptionRecord.ExceptionCode;
                const exc_addr = ev.u.Exception.ExceptionRecord.ExceptionAddress;
                if (exc_code == EXCEPTION_BREAKPOINT or exc_code == STATUS_WX86_BREAKPOINT) {
                    if (bp_set and entry_point != null and exc_addr == entry_point) {
                        // LdrInitializeThunk has finished; loader lock is free!
                        _ = patchByte(pi.hProcess, entry_point.?, orig_byte);
                        _ = rewindIpByOne(pi.hThread);
                        _ = SuspendThread(pi.hThread);
                        _ = ContinueDebugEvent(ev.dwProcessId, ev.dwThreadId, DBG_CONTINUE);
                        _ = DebugActiveProcessStop(pi.dwProcessId);
                        detached = true;
                        break;
                    }
                    // Initial OS loader breakpoint: keep going until entry_point.
                    status = DBG_CONTINUE;
                } else {
                    status = DBG_EXCEPTION_NOT_HANDLED;
                }
            },
            EXIT_PROCESS_DEBUG_EVENT => {
                const code = ev.u.ExitProcess.dwExitCode;
                _ = ContinueDebugEvent(ev.dwProcessId, ev.dwThreadId, DBG_CONTINUE);
                return @truncate(code);
            },
            else => {},
        }
        _ = ContinueDebugEvent(ev.dwProcessId, ev.dwThreadId, status);
    }

    if (!detached) {
        std.debug.print("Error: failed to hit entry-point breakpoint before injection\n", .{});
        return 1;
    }

    for (dlls.items) |dll_path| {
        injectDllW(allocator, pi.hProcess, dll_path) catch {
            _ = ResumeThread(pi.hThread);
            return 1;
        };
    }

    _ = ResumeThread(pi.hThread);

    _ = WaitForSingleObject(pi.hProcess, INFINITE);
    var exit_code: windows.DWORD = 0;
    _ = GetExitCodeProcess(pi.hProcess, &exit_code);
    return @truncate(exit_code);
}

pub fn main(init: std.process.Init) !void {
    const args = try init.minimal.args.toSlice(init.arena.allocator());
    if (args.len >= 2 and std.mem.eql(u8, args[1], "--launch")) {
        const code = try launchWithDlls(init.arena.allocator(), args[1..]);
        std.process.exit(code);
    }
    if (args.len >= 6 and args.len % 3 == 0 and std.mem.eql(u8, args[1], "--hashes")) {
        std.process.exit(@intFromEnum(try hashes.write(init.arena.allocator(), args[2], args[3..])));
    }
    if (args.len != 3) {
        std.debug.print(
            "Usage: <pid> <dll_path>\n" ++
                "       --hashes <exe> (<name> <rva> <sha1>)...\n" ++
                "       --launch <dll_path> [--launch <dll_path>...] [--import <name> <path>...] -- <exe_path> [args...]\n",
            .{},
        );
        std.process.exit(1);
    }

    const pid = std.fmt.parseInt(u32, args[1], 10) catch {
        std.debug.print("Error: Invalid PID\n", .{});
        std.process.exit(1);
    };

    const dll_path = args[2];
    std.debug.print("Injecting {s} into process {d}\n", .{ dll_path, pid });

    const process_handle = OpenProcess(
        PROCESS_CREATE_THREAD | PROCESS_QUERY_INFORMATION | PROCESS_VM_OPERATION | PROCESS_VM_WRITE | PROCESS_VM_READ,
        windows.BOOL.FALSE,
        pid,
    ) orelse {
        const error_code = GetLastError();
        std.debug.print("Error: Failed to open process with PID {d} (Error: {d})\n", .{ pid, error_code });
        std.process.exit(1);
    };

    const kernel32 = GetModuleHandleA("kernel32.dll") orelse {
        const error_code = GetLastError();
        std.debug.print("Error: Failed to get kernel32.dll handle (Error: {d})\n", .{error_code});
        _ = CloseHandle(process_handle);
        std.process.exit(1);
    };

    const loadlibrary_addr = GetProcAddress(kernel32, "LoadLibraryA") orelse {
        const error_code = GetLastError();
        std.debug.print("Error: Failed to get LoadLibraryA address (Error: {d})\n", .{error_code});
        _ = CloseHandle(process_handle);
        std.process.exit(1);
    };

    const dll_path_len = dll_path.len + 1;
    const remote_memory = VirtualAllocEx(
        process_handle,
        null,
        dll_path_len,
        MEM_COMMIT | MEM_RESERVE,
        PAGE_READWRITE,
    ) orelse {
        const error_code = GetLastError();
        std.debug.print("Error: Failed to allocate memory in target process (Error: {d})\n", .{error_code});
        _ = CloseHandle(process_handle);
        std.process.exit(1);
    };

    const dll_path_z = try init.arena.allocator().dupeZ(u8, dll_path);
    if (WriteProcessMemory(process_handle, remote_memory, dll_path_z.ptr, dll_path_len, null) == .FALSE) {
        const error_code = GetLastError();
        std.debug.print("Error: Failed to write DLL path to target process (Error: {d})\n", .{error_code});
        _ = VirtualFreeEx(process_handle, remote_memory, 0, MEM_RELEASE);
        _ = CloseHandle(process_handle);
        std.process.exit(1);
    }

    const thread_handle = CreateRemoteThread(
        process_handle,
        null,
        0,
        loadlibrary_addr,
        remote_memory,
        0,
        null,
    ) orelse {
        const error_code = GetLastError();
        std.debug.print("Error: Failed to create remote thread (Error: {d})\n", .{error_code});
        _ = VirtualFreeEx(process_handle, remote_memory, 0, MEM_RELEASE);
        _ = CloseHandle(process_handle);
        std.process.exit(1);
    };

    const wait_result = WaitForSingleObject(thread_handle, INFINITE);

    if (wait_result != WAIT_OBJECT_0) {
        switch (wait_result) {
            WAIT_ABANDONED => std.debug.print("Error: Remote thread wait was abandoned\n", .{}),
            WAIT_TIMEOUT => std.debug.print("Error: Timed out waiting for remote thread\n", .{}),
            WAIT_FAILED => {
                const error_code = GetLastError();
                std.debug.print("Error: Wait for remote thread failed (Error: {d})\n", .{error_code});
            },
            else => std.debug.print("Error: Unexpected wait result {d}\n", .{wait_result}),
        }
        _ = VirtualFreeEx(process_handle, remote_memory, 0, MEM_RELEASE);
        _ = CloseHandle(thread_handle);
        _ = CloseHandle(process_handle);
        std.process.exit(1);
    }

    var exit_code: windows.DWORD = 0;
    if (GetExitCodeThread(thread_handle, &exit_code) == .FALSE) {
        const error_code = GetLastError();
        std.debug.print("Error: Failed to get remote thread exit code (Error: {d})\n", .{error_code});
        _ = VirtualFreeEx(process_handle, remote_memory, 0, MEM_RELEASE);
        _ = CloseHandle(thread_handle);
        _ = CloseHandle(process_handle);
        std.process.exit(1);
    }

    if (exit_code == 0 or exit_code == STILL_ACTIVE) {
        std.debug.print("Error: Remote LoadLibraryA returned a null module handle\n", .{});
        _ = VirtualFreeEx(process_handle, remote_memory, 0, MEM_RELEASE);
        _ = CloseHandle(thread_handle);
        _ = CloseHandle(process_handle);
        std.process.exit(1);
    }

    if (VirtualFreeEx(process_handle, remote_memory, 0, MEM_RELEASE) == .FALSE) {
        const error_code = GetLastError();
        std.debug.print("Warning: Failed to free remote memory (Error: {d})\n", .{error_code});
    }

    _ = CloseHandle(thread_handle);
    _ = CloseHandle(process_handle);

    std.debug.print("DLL injection completed successfully (module handle: 0x{x})\n", .{exit_code});
}
