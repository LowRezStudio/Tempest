using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Runtime.Versioning;
using System.Text;

namespace Tempest.CLI.Launcher;

/// <summary>
/// Native Windows early launcher: starts the game under <c>DEBUG_ONLY_THIS_PROCESS</c>,
/// places a one-byte <c>0xCC</c> breakpoint at <c>lpStartAddress</c> so we break right
/// after <c>LdrInitializeThunk</c> releases the loader lock (and before the executable's
/// entry point executes a single instruction), restores the byte, rewinds RIP/EIP,
/// detaches the debugger, injects the V3 modloader DLL, applies <see cref="PackageHashes"/>,
/// and resumes the main thread. On the way there <see cref="ImportRedirect"/> makes the modules that
/// Windows loads first use mods' DLLs.
/// </summary>
internal static class EarlyLaunch
{
    [SupportedOSPlatform("windows")]
    public static async Task<Process> StartWithDllAsync(
        string exePath,
        IReadOnlyList<string> args,
        IReadOnlyDictionary<string, string?> environment,
        string dllPath,
        bool is64Bit,
        IReadOnlyList<PackageHashes.Patch> hashPatches,
        IReadOnlyDictionary<string, string>? modDlls = null)
    {
        var cmdLine = new StringBuilder();
        AppendQuoted(cmdLine, exePath);
        foreach (var arg in args)
        {
            cmdLine.Append(' ');
            AppendQuoted(cmdLine, arg);
        }

        var workingDir = Path.GetDirectoryName(exePath);
        var si = new STARTUPINFO { cb = System.Runtime.InteropServices.Marshal.SizeOf<STARTUPINFO>() };
        var cmdBuilder = new StringBuilder(cmdLine.ToString());

        var envBlock = BuildEnvironmentBlock(environment, modDlls);
        var envHandle = GCHandle.Alloc(envBlock, GCHandleType.Pinned);
        PROCESS_INFORMATION pi;
        try
        {
            if (!CreateProcessW(
                    exePath,
                    cmdBuilder,
                    IntPtr.Zero,
                    IntPtr.Zero,
                    false,
                    DebugOnlyThisProcess | CreateUnicodeEnvironment,
                    envHandle.AddrOfPinnedObject(),
                    workingDir,
                    ref si,
                    out pi))
            {
                throw new InvalidOperationException($"CreateProcessW failed for '{exePath}' (error {System.Runtime.InteropServices.Marshal.GetLastWin32Error()})");
            }
        }
        finally
        {
            envHandle.Free();
        }

        try
        {
            DebugSetProcessKillOnExit(false);

            IntPtr entryPoint = IntPtr.Zero;
            byte origByte = 0;
            bool bpSet = false;
            bool detached = false;
            var ev = new DEBUG_EVENT();

            while (WaitForDebugEvent(ref ev, Infinite))
            {
                var status = DbgContinue;
                if (ev.dwDebugEventCode == CreateProcessDebugEvent)
                {
                    var hFile = ev.u.CreateProcessInfo.hFile;
                    if (hFile != IntPtr.Zero) CloseHandle(hFile);
                    if (modDlls != null) ImportRedirect.Apply(pi.hProcess, ev.u.CreateProcessInfo.lpBaseOfImage, modDlls);
                    entryPoint = ev.u.CreateProcessInfo.lpStartAddress;
                    if (entryPoint != IntPtr.Zero)
                    {
                        var buf = new byte[1];
                        if (ReadProcessMemory(pi.hProcess, entryPoint, buf, 1, out var read) && read == 1)
                        {
                            origByte = buf[0];
                            bpSet = PatchByte(pi.hProcess, entryPoint, 0xCC);
                        }
                    }
                }
                else if (ev.dwDebugEventCode == LoadDllDebugEvent)
                {
                    var hFile = ev.u.LoadDll.hFile;
                    if (hFile != IntPtr.Zero) CloseHandle(hFile);
                    if (modDlls != null) ImportRedirect.Apply(pi.hProcess, ev.u.LoadDll.lpBaseOfDll, modDlls);
                }
                else if (ev.dwDebugEventCode == ExceptionDebugEvent)
                {
                    var excCode = ev.u.Exception.ExceptionRecord.ExceptionCode;
                    var excAddr = ev.u.Exception.ExceptionRecord.ExceptionAddress;
                    if (excCode is ExceptionBreakpoint or StatusWx86Breakpoint)
                    {
                        if (bpSet && entryPoint != IntPtr.Zero && excAddr == entryPoint)
                        {
                            PatchByte(pi.hProcess, entryPoint, origByte);
                            RewindIpByOne(pi.hThread, is64Bit);
                            SuspendThread(pi.hThread);
                            ContinueDebugEvent(ev.dwProcessId, ev.dwThreadId, DbgContinue);
                            DebugActiveProcessStop(ev.dwProcessId);
                            detached = true;
                            break;
                        }
                        status = DbgContinue;
                    }
                    else
                    {
                        status = DbgExceptionNotHandled;
                    }
                }
                else if (ev.dwDebugEventCode == ExitProcessDebugEvent)
                {
                    ContinueDebugEvent(ev.dwProcessId, ev.dwThreadId, DbgContinue);
                    break;
                }

                ContinueDebugEvent(ev.dwProcessId, ev.dwThreadId, status);
            }

            if (detached)
            {
                var process = Process.GetProcessById((int)pi.dwProcessId);
                // Opened while the game is still suspended, so its exit code can be read however soon it exits.
                _ = process.SafeHandle;
                try
                {
                    if (!await RemoteLoadLibrary.InjectAsync((int)pi.dwProcessId, dllPath, is64Bit))
                    {
                        if (Antivirus.Removed(dllPath) || Antivirus.Refuses(dllPath)) Antivirus.Report(Path.GetDirectoryName(dllPath)!);
                        ModLoader.ReportNotLoaded("failed");
                    }
                    if (hashPatches.Count > 0)
                        PackageHashes.Apply(process, hashPatches);
                }
                finally
                {
                    ResumeThread(pi.hThread);
                }
                return process;
            }

            ResumeThread(pi.hThread);
            return Process.GetProcessById((int)pi.dwProcessId);
        }
        finally
        {
            CloseHandle(pi.hThread);
            CloseHandle(pi.hProcess);
        }
    }

    [SupportedOSPlatform("windows")]
    private static bool PatchByte(IntPtr process, IntPtr addr, byte value)
    {
        if (!VirtualProtectEx(process, addr, 1, PageExecuteReadWrite, out var oldProtect))
            return false;
        var ok = WriteProcessMemory(process, addr, [value], 1, out _);
        VirtualProtectEx(process, addr, 1, oldProtect, out _);
        FlushInstructionCache(process, addr, 1);
        return ok;
    }

    [SupportedOSPlatform("windows")]
    private static bool RewindIpByOne(IntPtr thread, bool is64Bit)
    {
        // Allocate 16-byte-aligned memory for CONTEXT (1232 bytes for x64, 716 for x86).
        var raw = System.Runtime.InteropServices.Marshal.AllocHGlobal(1280 + 16);
        try
        {
            var aligned = (IntPtr)(((long)raw + 15) & ~15L);
            for (var i = 0; i < 1280; i += 8)
                System.Runtime.InteropServices.Marshal.WriteInt64(aligned, i, 0);
            if (is64Bit)
            {
                // CONTEXT_CONTROL (AMD64) = 0x00100001, ContextFlags at +0x30, Rip at +0xF8
                System.Runtime.InteropServices.Marshal.WriteInt32(aligned, 0x30, 0x00100001);
                if (!GetThreadContext(thread, aligned)) return false;
                var rip = System.Runtime.InteropServices.Marshal.ReadInt64(aligned, 0xF8);
                System.Runtime.InteropServices.Marshal.WriteInt64(aligned, 0xF8, rip - 1);
                return SetThreadContext(thread, aligned);
            }
            else
            {
                // CONTEXT_CONTROL (i386) = 0x00010001, ContextFlags at +0x00, Eip at +0xB8
                System.Runtime.InteropServices.Marshal.WriteInt32(aligned, 0x00, 0x00010001);
                var useWow64 = Environment.Is64BitProcess;
                if (!(useWow64 ? Wow64GetThreadContext(thread, aligned) : GetThreadContext(thread, aligned)))
                    return false;
                var eip = System.Runtime.InteropServices.Marshal.ReadInt32(aligned, 0xB8);
                System.Runtime.InteropServices.Marshal.WriteInt32(aligned, 0xB8, eip - 1);
                return useWow64 ? Wow64SetThreadContext(thread, aligned) : SetThreadContext(thread, aligned);
            }
        }
        finally
        {
            System.Runtime.InteropServices.Marshal.FreeHGlobal(raw);
        }
    }

    private static byte[] BuildEnvironmentBlock(IReadOnlyDictionary<string, string?> extra, IReadOnlyDictionary<string, string>? modDlls)
    {
        var map = new SortedDictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        foreach (System.Collections.DictionaryEntry entry in Environment.GetEnvironmentVariables())
        {
            if (entry.Key is string k && entry.Value is string v)
                map[k] = v;
        }
        // Windows gives a process started by a debugger its debug heap, and keeps it on after the debugger
        // detaches. It makes the game's start so slow that it looks hung.
        map.TryAdd("_NO_DEBUG_HEAP", "1");
        foreach (var (k, v) in extra)
        {
            if (v == null) map.Remove(k);
            else map[k] = v;
        }
        // A mod's DLL can forward its functions to one that only the mod has. No import names that one for
        // ImportRedirect to change, but Windows looks for it in PATH.
        if (modDlls is { Count: > 0 })
        {
            var folders = modDlls.Values.Select(Path.GetDirectoryName).Distinct(StringComparer.OrdinalIgnoreCase);
            map["PATH"] = string.Join(';', folders.Append(map.GetValueOrDefault("PATH")).Where(p => !string.IsNullOrEmpty(p)));
        }
        var sb = new StringBuilder();
        foreach (var (k, v) in map)
            sb.Append(k).Append('=').Append(v).Append('\0');
        sb.Append('\0');
        return Encoding.Unicode.GetBytes(sb.ToString());
    }

    private static void AppendQuoted(StringBuilder sb, string arg)
    {
        if (arg.Length > 0 && arg.IndexOfAny([' ', '\t', '"']) < 0)
        {
            sb.Append(arg);
            return;
        }
        sb.Append('"');
        var backslashes = 0;
        foreach (var c in arg)
        {
            if (c == '\\') backslashes++;
            else if (c == '"')
            {
                sb.Append('\\', backslashes * 2 + 1).Append('"');
                backslashes = 0;
            }
            else
            {
                if (backslashes > 0) sb.Append('\\', backslashes);
                sb.Append(c);
                backslashes = 0;
            }
        }
        if (backslashes > 0) sb.Append('\\', backslashes * 2);
        sb.Append('"');
    }

    private const uint DebugOnlyThisProcess = 0x00000002;
    private const uint CreateUnicodeEnvironment = 0x00000400;
    private const uint PageExecuteReadWrite = 0x40;
    private const uint ExceptionDebugEvent = 1;
    private const uint CreateProcessDebugEvent = 3;
    private const uint ExitProcessDebugEvent = 5;
    private const uint LoadDllDebugEvent = 6;
    private const uint DbgContinue = 0x00010002;
    private const uint DbgExceptionNotHandled = 0x80010001;
    private const uint ExceptionBreakpoint = 0x80000003;
    private const uint StatusWx86Breakpoint = 0x4000001F;
    private const uint Infinite = 0xFFFFFFFF;

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct STARTUPINFO
    {
        public int cb;
        public string? lpReserved;
        public string? lpDesktop;
        public string? lpTitle;
        public int dwX;
        public int dwY;
        public int dwXSize;
        public int dwYSize;
        public int dwXCountChars;
        public int dwYCountChars;
        public int dwFillAttribute;
        public int dwFlags;
        public short wShowWindow;
        public short cbReserved2;
        public IntPtr lpReserved2;
        public IntPtr hStdInput;
        public IntPtr hStdOutput;
        public IntPtr hStdError;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct PROCESS_INFORMATION
    {
        public IntPtr hProcess;
        public IntPtr hThread;
        public uint dwProcessId;
        public uint dwThreadId;
    }

    // Only the start of the native record: its trailing parameters would be a managed array, which
    // .NET refuses to overlap with the pointers of the other events in DEBUG_EVENT_UNION.
    [StructLayout(LayoutKind.Sequential)]
    private struct EXCEPTION_RECORD
    {
        public uint ExceptionCode;
        public uint ExceptionFlags;
        public IntPtr ExceptionRecord;
        public IntPtr ExceptionAddress;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct EXCEPTION_DEBUG_INFO
    {
        public EXCEPTION_RECORD ExceptionRecord;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct CREATE_PROCESS_DEBUG_INFO
    {
        public IntPtr hFile;
        public IntPtr hProcess;
        public IntPtr hThread;
        public IntPtr lpBaseOfImage;
        public uint dwDebugInfoFileOffset;
        public uint nDebugInfoSize;
        public IntPtr lpThreadLocalBase;
        public IntPtr lpStartAddress;
        public IntPtr lpImageName;
        public ushort fUnicode;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct LOAD_DLL_DEBUG_INFO
    {
        public IntPtr hFile;
        public IntPtr lpBaseOfDll;
        public uint dwDebugInfoFileOffset;
        public uint nDebugInfoSize;
        public IntPtr lpImageName;
        public ushort fUnicode;
    }

    [StructLayout(LayoutKind.Explicit, Size = 160)]
    private struct DEBUG_EVENT_UNION
    {
        [FieldOffset(0)] public EXCEPTION_DEBUG_INFO Exception;
        [FieldOffset(0)] public CREATE_PROCESS_DEBUG_INFO CreateProcessInfo;
        [FieldOffset(0)] public LOAD_DLL_DEBUG_INFO LoadDll;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct DEBUG_EVENT
    {
        public uint dwDebugEventCode;
        public uint dwProcessId;
        public uint dwThreadId;
        public DEBUG_EVENT_UNION u;
    }

    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    private static extern bool CreateProcessW(
        string? lpApplicationName,
        StringBuilder lpCommandLine,
        IntPtr lpProcessAttributes,
        IntPtr lpThreadAttributes,
        bool bInheritHandles,
        uint dwCreationFlags,
        IntPtr lpEnvironment,
        string? lpCurrentDirectory,
        ref STARTUPINFO lpStartupInfo,
        out PROCESS_INFORMATION lpProcessInformation);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool WaitForDebugEvent(ref DEBUG_EVENT lpDebugEvent, uint dwMilliseconds);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool ContinueDebugEvent(uint dwProcessId, uint dwThreadId, uint dwContinueStatus);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool DebugSetProcessKillOnExit(bool killOnExit);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool DebugActiveProcessStop(uint dwProcessId);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool VirtualProtectEx(IntPtr hProcess, IntPtr lpAddress, nint dwSize, uint flNewProtect, out uint lpflOldProtect);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool ReadProcessMemory(IntPtr hProcess, IntPtr lpBaseAddress, byte[] lpBuffer, nint nSize, out nint lpNumberOfBytesRead);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool WriteProcessMemory(IntPtr hProcess, IntPtr lpBaseAddress, byte[] lpBuffer, nint nSize, out nint lpNumberOfBytesWritten);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool FlushInstructionCache(IntPtr hProcess, IntPtr lpBaseAddress, nint dwSize);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern uint SuspendThread(IntPtr hThread);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern uint ResumeThread(IntPtr hThread);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool GetThreadContext(IntPtr hThread, IntPtr lpContext);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool SetThreadContext(IntPtr hThread, IntPtr lpContext);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool Wow64GetThreadContext(IntPtr hThread, IntPtr lpContext);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool Wow64SetThreadContext(IntPtr hThread, IntPtr lpContext);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool CloseHandle(IntPtr hObject);
}
