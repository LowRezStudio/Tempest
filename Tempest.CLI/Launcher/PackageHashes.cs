using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text;
using Tempest.CLI.Extensions;
using Tempest.CLI.Mods;

namespace Tempest.CLI.Launcher;

/// <summary>
/// The client carries a SHA-1 of every script package (and of the startup maps and some shaders) as
/// RCDATA resource 1010, <c>name\0</c> followed by 20 hash bytes per file, and refuses to start when a
/// listed file differs ("SHA Verification failed ... Bad hash"). FSHA1::InitializeFileHashesFromBuffer
/// keeps pointers into the resource rather than copies, so a mod's replacement of a listed file is let
/// through by writing its hash over the entry in the started process before the file is opened.
/// On Windows the CLI writes it itself; under Wine inject32/64.exe does, run in the game's prefix.
/// </summary>
internal static class PackageHashes
{
    private const uint ResourceTypeRcData = 10;
    private const uint HashTableResourceId = 1010;
    private const int HashLength = 20;

    public readonly record struct Patch(string Name, uint Rva, byte[] Hash);

    /// <summary>Hashes to write for the listed files that enabled mods replaced.</summary>
    public static List<Patch> ForMods(string exePath, string gamePath)
    {
        if (!File.Exists(ModCommands.GetMetadataPath(gamePath))) return [];
        var modFiles = ModCommands.LoadMetadata(gamePath)
            .Where(m => m.Enabled)
            .SelectMany(m => m.OwnedFiles.Concat(m.DeltaFiles))
            .Distinct(StringComparer.OrdinalIgnoreCase)
            .ToList();
        if (modFiles.Count == 0) return [];

        var resolvedGame = GameFolderResolver.Resolve(gamePath);
        var v3Targets = V3Resolver.ReadManifestTargets(GameInstances.ModsRoot(gamePath));
        var table = ReadTable(exePath);
        var patches = new List<Patch>();
        foreach (var file in modFiles)
        {
            var name = Path.GetFileName(file);
            if (!table.TryGetValue(name, out var entry)) continue;
            var actualFile = file;
            try
            {
                var rel = Path.GetRelativePath(resolvedGame, file).Replace('\\', '/');
                if (v3Targets.TryGetValue(rel, out var redirected) && File.Exists(redirected))
                    actualFile = redirected;
            }
            catch { }
            if (!File.Exists(actualFile)) continue;
            using var stream = File.OpenRead(actualFile);
            var hash = SHA1.HashData(stream);
            if (!hash.AsSpan().SequenceEqual(entry.Hash))
                patches.Add(new Patch(entry.Name, entry.Rva, hash));
        }
        return patches;
    }

    /// <summary>When the installed mods last changed.</summary>
    public static DateTime ModsChangedAt(string gamePath) => File.GetLastWriteTimeUtc(ModCommands.GetMetadataPath(gamePath));

    /// <summary>
    /// Under Wine: writes <paramref name="patches"/> into the game as soon as it is up, then keeps its
    /// hashes current while mods change. The CLI that launched the game does the latter, rather than
    /// the mod command as on Windows, because only it knows which Wine and prefix the game runs in.
    /// </summary>
    /// <param name="modsChanged"><see cref="ModsChangedAt"/> from before the patches were computed.</param>
    public static async Task FollowUnderWineAsync(Process process, string exePath, string gamePath, bool is64Bit, List<Patch> patches, DateTime modsChanged)
    {
        try
        {
            await WriteUnderWineAsync(process, exePath, is64Bit, patches, starting: true);
            var written = patches;
            while (!process.HasExited)
            {
                await Task.Delay(TimeSpan.FromSeconds(1));
                if (ModsChangedAt(gamePath) == modsChanged) continue;

                List<Patch> wanted;
                // The mod command still rebuilds game files after it wrote the list; this waits for it.
                using (await ModLock.AcquireAsync(gamePath, readOnly: true))
                {
                    modsChanged = ModsChangedAt(gamePath);
                    wanted = ForMods(exePath, gamePath);
                }
                var table = ReadTable(exePath);
                var restored = written.Where(w => wanted.All(p => p.Name != w.Name)).Select(w => w with { Hash = table[w.Name].Hash });
                await WriteUnderWineAsync(process, exePath, is64Bit, [.. wanted, .. restored], starting: false);
                written = wanted;
            }
        }
        catch (Exception ex)
        {
            Console.Error.WriteLine($"[hashes] could not update the game's SHA-1 table: {ex.Message}");
        }
    }

    /// <param name="starting">Whether the game is only starting, so that another window of it which
    /// has the hashes already is not taken for it.</param>
    private static async Task WriteUnderWineAsync(Process process, string exePath, bool is64Bit, List<Patch> patches, bool starting)
    {
        if (patches.Count == 0) return;
        // inject32/64.exe --hashes <exe> (<name> <rva> <sha1>)...; the exit codes are those of inject/hashes.zig.
        List<string> arguments = ["--hashes", @"\\?\unix" + Path.GetFullPath(exePath).Replace('/', '\\')];
        foreach (var patch in patches)
            arguments.AddRange([patch.Name, patch.Rva.ToString("x"), Convert.ToHexStringLower(patch.Hash)]);

        var unchanged = false;
        var started = Stopwatch.StartNew();
        // As long as DLL injection waits: Proton may have a prefix to set up first.
        while (!process.HasExited && started.Elapsed < TimeSpan.FromSeconds(90))
        {
            if (WineExtensions.IsStarted(Path.GetFileName(exePath)))
            {
                var (exitCode, output) = await ProcessExtensions.RunInjectorAsync(is64Bit, arguments);
                foreach (var line in output.Split('\n', StringSplitOptions.TrimEntries | StringSplitOptions.RemoveEmptyEntries))
                    Console.Error.WriteLine($"[hashes] {line}");
                if (exitCode == 0) return;
                unchanged = exitCode == 3;
                if (unchanged && !starting) return;
                if (!unchanged && exitCode != 2) break;
            }
            await Task.Delay(TimeSpan.FromMilliseconds(250));
        }
        if (!unchanged && !process.HasExited)
            Console.Error.WriteLine($"[hashes] could not update the SHA-1 of {string.Join(", ", patches.Select(p => p.Name))}: the game may refuse to load what a mod replaced");
    }

    /// <summary>
    /// For a mod change made while the game runs: writes the current hash of each of
    /// <paramref name="files"/> the running game lists into it, so the file a mod replaced (or a
    /// removal restored) passes the check the next time the game opens it. Under Wine
    /// <see cref="FollowUnderWineAsync"/> does this from the CLI that launched the game.
    /// </summary>
    public static void ApplyToRunning(string gamePath, IEnumerable<string> files)
    {
        // The running game may be another instance, whose files these are not.
        if (!OperatingSystem.IsWindows() || GameInstances.IsShared(gamePath)) return;
        var existing = files.Distinct(StringComparer.OrdinalIgnoreCase).Where(File.Exists).ToList();
        if (existing.Count == 0) return;
        var resolvedGame = GameFolderResolver.Resolve(gamePath);
        var v3Targets = V3Resolver.ReadManifestTargets(resolvedGame);
        foreach (var (process, exePath) in RunningGames(resolvedGame))
        {
            using (process)
            {
                try
                {
                    var table = ReadTable(exePath);
                    var patches = new List<Patch>();
                    foreach (var file in existing)
                    {
                        var name = Path.GetFileName(file);
                        if (!table.TryGetValue(name, out var entry)) continue;
                        var actualFile = file;
                        try
                        {
                            var rel = Path.GetRelativePath(resolvedGame, file).Replace('\\', '/');
                            if (v3Targets.TryGetValue(rel, out var redirected) && File.Exists(redirected))
                                actualFile = redirected;
                        }
                        catch { }
                        using var stream = File.OpenRead(actualFile);
                        patches.Add(new Patch(entry.Name, entry.Rva, SHA1.HashData(stream)));
                    }
                    Apply(process, patches);
                }
                catch (Exception ex)
                {
                    Console.Error.WriteLine($"[hashes] could not update the running game (pid {process.Id}): {ex.Message}");
                }
            }
        }
    }

    /// <summary>Processes started from an executable under the game's <c>Binaries</c> folder, with that executable.</summary>
    private static List<(Process Process, string ExePath)> RunningGames(string resolvedGame)
    {
        var binaries = Path.Combine(resolvedGame, "Binaries");
        if (!Directory.Exists(binaries)) return [];
        var prefix = Path.TrimEndingDirectorySeparator(Path.GetFullPath(binaries)) + Path.DirectorySeparatorChar;
        var names = Directory.EnumerateFiles(binaries, "*.exe", SearchOption.AllDirectories)
            .Select(Path.GetFileNameWithoutExtension)
            .OfType<string>()
            .ToHashSet(StringComparer.OrdinalIgnoreCase);
        var found = new List<(Process, string)>();
        foreach (var process in Process.GetProcesses())
        {
            string? exe = null;
            if (names.Contains(process.ProcessName))
            {
                try { exe = process.MainModule?.FileName; }
                catch { }
            }
            if (exe != null && exe.StartsWith(prefix, StringComparison.OrdinalIgnoreCase)) found.Add((process, exe));
            else process.Dispose();
        }
        return found;
    }

    /// <summary>Writes the hashes into the started game, on native Windows.</summary>
    public static void Apply(Process process, IReadOnlyList<Patch> patches)
    {
        if (patches.Count == 0) return;
        var names = string.Join(", ", patches.Select(p => p.Name));
        if (!OperatingSystem.IsWindows() || !Environment.Is64BitProcess)
        {
            Console.Error.WriteLine($"[hashes] {names} replaced by a mod: the game will refuse to load it (its SHA-1 check can only be updated by a 64-bit CLI)");
            return;
        }

        var info = new ProcessBasicInformation();
        // PEB.ImageBaseAddress (+0x10 in the native PEB, also for a WOW64 client).
        if (NtQueryInformationProcess(process.Handle, 0, ref info, System.Runtime.InteropServices.Marshal.SizeOf<ProcessBasicInformation>(), out _) != 0 ||
            !ReadProcessMemory(process.Handle, info.PebBaseAddress + 0x10, out var imageBase, IntPtr.Size, out _))
        {
            Console.Error.WriteLine($"[hashes] could not find the game's image to update the SHA-1 of {names} (error {System.Runtime.InteropServices.Marshal.GetLastWin32Error()})");
            return;
        }

        foreach (var patch in patches)
        {
            var address = imageBase + (nint)patch.Rva;
            var ok = VirtualProtectEx(process.Handle, address, HashLength, PageReadWrite, out var previous) &&
                     WriteProcessMemory(process.Handle, address, patch.Hash, HashLength, out _);
            var error = System.Runtime.InteropServices.Marshal.GetLastWin32Error();
            if (ok) VirtualProtectEx(process.Handle, address, HashLength, previous, out _);
            Console.Error.WriteLine(ok
                ? $"[hashes] {patch.Name}: the game now expects {Convert.ToHexStringLower(patch.Hash)}"
                : $"[hashes] {patch.Name}: could not update the game's SHA-1 (error {error})");
        }
    }

    /// <summary>File name to its spelling in the table and the RVA and value of its hash.</summary>
    private static Dictionary<string, Patch> ReadTable(string exePath)
    {
        var table = new Dictionary<string, Patch>(StringComparer.OrdinalIgnoreCase);
        using var fs = File.OpenRead(exePath);
        using var reader = new BinaryReader(fs);
        uint U32(long at)
        {
            fs.Position = at;
            return reader.ReadUInt32();
        }
        ushort U16(long at)
        {
            fs.Position = at;
            return reader.ReadUInt16();
        }

        var pe = U32(0x3C);
        if (U32(pe) != 0x00004550) return table; // "PE\0\0"
        var sectionCount = U16(pe + 6);
        var optionalHeader = pe + 24;
        var dataDirectories = optionalHeader + (U16(optionalHeader) == 0x20B ? 112 : 96);
        var resourceRva = U32(dataDirectories + 2 * 8);
        if (resourceRva == 0) return table;
        var sectionTable = optionalHeader + U16(pe + 20);

        long Offset(uint rva)
        {
            for (var i = 0; i < sectionCount; i++)
            {
                var section = sectionTable + i * 40;
                var start = U32(section + 12);
                if (rva >= start && rva < start + Math.Max(U32(section + 8), U32(section + 16)))
                    return U32(section + 20) + (rva - start);
            }
            throw new InvalidDataException($"RVA 0x{rva:x} lies outside every section of {exePath}");
        }

        var root = Offset(resourceRva);
        // One level of the resource tree: the entry with this numeric id, or the first entry.
        long Child(long directory, uint? id)
        {
            var count = U16(directory + 12) + U16(directory + 14);
            for (var i = 0; i < count; i++)
            {
                var entry = directory + 16 + i * 8;
                if (id is { } wanted && U32(entry) != wanted) continue;
                return root + (U32(entry + 4) & 0x7FFF_FFFF);
            }
            return -1;
        }

        var type = Child(root, ResourceTypeRcData);
        var name = type < 0 ? -1 : Child(type, HashTableResourceId);
        var dataEntry = name < 0 ? -1 : Child(name, null);
        if (dataEntry < 0) return table;
        var dataRva = U32(dataEntry);
        var data = new byte[U32(dataEntry + 4)];
        fs.Position = Offset(dataRva);
        fs.ReadExactly(data);

        for (var p = 0; p < data.Length;)
        {
            var end = Array.IndexOf(data, (byte)0, p);
            if (end <= p || end + 1 + HashLength > data.Length) break;
            var listed = Encoding.ASCII.GetString(data, p, end - p);
            table[listed] = new Patch(listed, (uint)(dataRva + end + 1), data[(end + 1)..(end + 1 + HashLength)]);
            p = end + 1 + HashLength;
        }
        return table;
    }

    private const uint PageReadWrite = 0x04;

    [StructLayout(LayoutKind.Sequential)]
    private struct ProcessBasicInformation
    {
        public IntPtr ExitStatus;
        public IntPtr PebBaseAddress;
        public IntPtr AffinityMask;
        public IntPtr BasePriority;
        public IntPtr UniqueProcessId;
        public IntPtr InheritedFromUniqueProcessId;
    }

    [DllImport("ntdll.dll")]
    private static extern int NtQueryInformationProcess(IntPtr processHandle, int processInformationClass, ref ProcessBasicInformation processInformation, int processInformationLength, out int returnLength);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool ReadProcessMemory(IntPtr hProcess, IntPtr lpBaseAddress, out IntPtr lpBuffer, nint nSize, out nint lpNumberOfBytesRead);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool WriteProcessMemory(IntPtr hProcess, IntPtr lpBaseAddress, byte[] lpBuffer, nint nSize, out nint lpNumberOfBytesWritten);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool VirtualProtectEx(IntPtr hProcess, IntPtr lpAddress, nint dwSize, uint flNewProtect, out uint lpflOldProtect);
}
