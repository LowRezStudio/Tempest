using System.Runtime.InteropServices;
using System.Runtime.Versioning;
using System.Text;

namespace Tempest.CLI.Launcher;

/// <summary>
/// Points the imports of a module at mods' DLLs. Called from <see cref="EarlyLaunch"/>'s debug loop when Windows has
/// mapped a module but not yet read what it imports, long before the modloader's hooks are there to redirect a file.
/// An import may name a full path, so only the name changes, in the process and never on disk.
/// </summary>
[SupportedOSPlatform("windows")]
internal static class ImportRedirect
{
    private const int MaxImports = 1024;

    /// <param name="dlls">DLL name to the file to load instead; case-insensitive.</param>
    public static void Apply(IntPtr process, IntPtr module, IReadOnlyDictionary<string, string> dlls)
    {
        if (dlls.Count == 0 || module == IntPtr.Zero) return;
        if (!TryReadUInt32(process, module + 0x3C, out var pe)) return;
        var optional = module + (nint)pe + 24;
        if (!TryReadUInt32(process, optional, out var magic)) return;
        var is64Bit = (magic & 0xFFFF) == 0x20B;
        // The second data directory lists the imports.
        if (!TryReadUInt32(process, optional + (is64Bit ? 112 : 96) + 8, out var imports) || imports == 0) return;

        for (var i = 0; i < MaxImports; i++)
        {
            var nameField = module + (nint)imports + i * 20 + 12;
            if (!TryReadUInt32(process, nameField, out var nameRva) || nameRva == 0) return;
            var name = ReadName(process, module + (nint)nameRva);
            if (name == null || !dlls.TryGetValue(name, out var target)) continue;
            Console.Error.WriteLine(Redirect(process, module, is64Bit, nameField, target)
                ? $"[inject] {name}: loading {target}"
                : $"Warning: a mod's {name} will not load: could not point the game at {target}");
        }
    }

    private static bool Redirect(IntPtr process, IntPtr module, bool is64Bit, IntPtr nameField, string target)
    {
        if (!File.Exists(target) || ToAnsi(target) is not { } path) return false;
        var remote = AllocateAbove(process, module, is64Bit, path.Length);
        if (remote == IntPtr.Zero || !WriteProcessMemory(process, remote, path, path.Length, out _)) return false;

        var rva = BitConverter.GetBytes(unchecked((uint)((long)remote - (long)module)));
        if (!VirtualProtectEx(process, nameField, rva.Length, PageReadWrite, out var old)) return false;
        var written = WriteProcessMemory(process, nameField, rva, rva.Length, out _);
        VirtualProtectEx(process, nameField, rva.Length, old, out _);
        return written;
    }

    /// <summary>Memory an import can name: it has 32 bits, counted up from the module (and wrapping around in a 32-bit process).</summary>
    private static IntPtr AllocateAbove(IntPtr process, IntPtr module, bool is64Bit, int size)
    {
        if (!is64Bit) return VirtualAllocEx(process, IntPtr.Zero, size, MemCommit | MemReserve, PageReadWrite);

        const long granularity = 0x10000;
        var end = (long)module + uint.MaxValue - size;
        var address = (long)module;
        while (address < end && VirtualQueryEx(process, (IntPtr)address, out var region, System.Runtime.InteropServices.Marshal.SizeOf<MEMORY_BASIC_INFORMATION>()) != 0)
        {
            var next = (long)region.BaseAddress + (long)region.RegionSize;
            var start = ((long)region.BaseAddress + granularity - 1) & -granularity;
            if (region.State == MemFree && start < end && start + size <= next)
            {
                var memory = VirtualAllocEx(process, (IntPtr)start, size, MemCommit | MemReserve, PageReadWrite);
                if (memory != IntPtr.Zero) return memory;
            }
            if (next <= address) break;
            address = next;
        }
        return IntPtr.Zero;
    }

    /// <summary>Import names are in the system's ANSI code page. A path it cannot spell is tried by its short name.</summary>
    private static byte[]? ToAnsi(string path)
    {
        if (Encode(path) is { } bytes) return bytes;
        var buffer = new char[1024];
        var length = GetShortPathNameW(path, buffer, buffer.Length);
        return length > 0 && length < buffer.Length ? Encode(new string(buffer, 0, length)) : null;

        static byte[]? Encode(string text)
        {
            var bytes = new byte[text.Length * 4 + 1];
            var length = WideCharToMultiByte(0, 0, text, text.Length, bytes, bytes.Length - 1, IntPtr.Zero, IntPtr.Zero);
            if (length <= 0) return null;
            var back = new char[bytes.Length];
            var chars = MultiByteToWideChar(0, 0, bytes, length, back, back.Length);
            return new string(back, 0, Math.Max(chars, 0)) == text ? bytes[..(length + 1)] : null;
        }
    }

    private static string? ReadName(IntPtr process, IntPtr address)
    {
        // Byte by byte: the name may be the last thing on a readable page.
        var name = new StringBuilder();
        var one = new byte[1];
        while (name.Length < 260)
        {
            if (!ReadProcessMemory(process, address + name.Length, one, 1, out _)) return null;
            if (one[0] == 0) return name.ToString();
            name.Append((char)one[0]);
        }
        return null;
    }

    private static bool TryReadUInt32(IntPtr process, IntPtr address, out uint value)
    {
        var bytes = new byte[4];
        var read = ReadProcessMemory(process, address, bytes, bytes.Length, out _);
        value = read ? BitConverter.ToUInt32(bytes) : 0;
        return read;
    }

    private const uint PageReadWrite = 0x04;
    private const uint MemCommit = 0x1000;
    private const uint MemReserve = 0x2000;
    private const uint MemFree = 0x10000;

    [StructLayout(LayoutKind.Sequential)]
    private struct MEMORY_BASIC_INFORMATION
    {
        public IntPtr BaseAddress;
        public IntPtr AllocationBase;
        public uint AllocationProtect;
        public ushort PartitionId;
        public IntPtr RegionSize;
        public uint State;
        public uint Protect;
        public uint Type;
    }

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern nint VirtualQueryEx(IntPtr hProcess, IntPtr lpAddress, out MEMORY_BASIC_INFORMATION lpBuffer, nint dwLength);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern IntPtr VirtualAllocEx(IntPtr hProcess, IntPtr lpAddress, nint dwSize, uint flAllocationType, uint flProtect);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool VirtualProtectEx(IntPtr hProcess, IntPtr lpAddress, nint dwSize, uint flNewProtect, out uint lpflOldProtect);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool ReadProcessMemory(IntPtr hProcess, IntPtr lpBaseAddress, byte[] lpBuffer, nint nSize, out nint lpNumberOfBytesRead);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool WriteProcessMemory(IntPtr hProcess, IntPtr lpBaseAddress, byte[] lpBuffer, nint nSize, out nint lpNumberOfBytesWritten);

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)]
    private static extern int GetShortPathNameW(string lpszLongPath, [Out] char[] lpszShortPath, int cchBuffer);

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)]
    private static extern int WideCharToMultiByte(uint codePage, uint flags, string text, int length, [Out] byte[] bytes, int size, IntPtr defaultChar, IntPtr usedDefault);

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)]
    private static extern int MultiByteToWideChar(uint codePage, uint flags, byte[] bytes, int size, [Out] char[] text, int length);
}
