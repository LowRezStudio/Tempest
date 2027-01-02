using Tempest.CLI.Rigby.Models;

namespace Tempest.CLI.Rigby;

internal static class RigbyOutputLayout
{
    public static string NormalizePrefix(string? prefix)
    {
        if (string.IsNullOrWhiteSpace(prefix))
            return string.Empty;

        return prefix.Trim().Trim('/').Trim('\\');
    }

    public static string ResolveEffectivePrefix(string outRoot, string manifestPrefix, IReadOnlyList<RigbyFile> files)
    {
        if (string.IsNullOrWhiteSpace(manifestPrefix))
            return string.Empty;

        if (!ShouldApplyManifestPrefix(outRoot, manifestPrefix))
            return string.Empty;

        // Flat Steam / existing game folder: if Binaries+Engine already at outRoot, never nest version subfolder
        if (Directory.Exists(Path.Combine(outRoot, "Binaries")) && Directory.Exists(Path.Combine(outRoot, "Engine")))
            return string.Empty;

        var sampleCount = Math.Min(files.Count, 256);
        var unprefixedExisting = 0;
        var prefixedExisting = 0;

        for (var i = 0; i < sampleCount; i++)
        {
            var file = files[i];
            if (File.Exists(Path.Combine(outRoot, file.Path)))
                unprefixedExisting += 1;

            if (File.Exists(Path.Combine(outRoot, manifestPrefix, file.Path)))
                prefixedExisting += 1;
        }

        return prefixedExisting > unprefixedExisting ? manifestPrefix : string.Empty;
    }

    public static bool IsPathWithinRoot(string rootPath, string candidatePath)
    {
        var relative = Path.GetRelativePath(rootPath, candidatePath);
        return relative != ".."
            && !relative.StartsWith($"..{Path.DirectorySeparatorChar}", StringComparison.Ordinal)
            && !relative.StartsWith($"..{Path.AltDirectorySeparatorChar}", StringComparison.Ordinal)
            && !Path.IsPathRooted(relative);
    }

    public static int DeleteUnexpectedFiles(string outRoot, HashSet<string> expectedFiles, bool keepMods = false)
    {
        if (!Directory.Exists(outRoot))
            return 0;

        // A folder can be linked to from several places: each is gone through once, and a file is
        // expected whichever of its paths the manifest spells.
        var comparer = GetPathComparer();
        var comparison = OperatingSystem.IsWindows() ? StringComparison.OrdinalIgnoreCase : StringComparison.Ordinal;
        var rootFull = Path.GetFullPath(outRoot);
        var realDirectories = new Dictionary<string, string>(comparer);
        string RealDirectory(string dir)
        {
            if (!IsPathWithinRoot(rootFull, dir) || Path.GetRelativePath(rootFull, dir) == ".") return dir;
            if (realDirectories.TryGetValue(dir, out var known)) return known;
            var info = new DirectoryInfo(dir);
            var target = info.LinkTarget == null ? null : info.ResolveLinkTarget(true)?.FullName;
            return realDirectories[dir] = target != null
                ? RealDirectory(target)
                : Path.Combine(RealDirectory(Path.GetDirectoryName(dir)!), Path.GetFileName(dir));
        }

        var expected = expectedFiles
            .Select(f => Path.Combine(RealDirectory(Path.GetDirectoryName(f)!), Path.GetFileName(f)))
            .ToHashSet(comparer);

        var directories = new List<string>();
        var seen = new HashSet<string>(comparer);
        var pending = new Stack<string>([rootFull]);
        var deletedFiles = 0;
        while (pending.TryPop(out var dir))
        {
            var real = RealDirectory(dir);
            if (!seen.Add(real)) continue;
            directories.Add(dir);
            foreach (var path in Directory.GetFiles(dir))
            {
                if (expected.Contains(Path.Combine(real, Path.GetFileName(path)))) continue;
                File.Delete(path);
                deletedFiles += 1;
            }
            foreach (var child in Directory.GetDirectories(dir))
            {
                if (keepMods
                    && string.Equals(dir, rootFull, comparison)
                    && string.Equals(Path.GetFileName(child), ".tempest", comparison))
                    continue;
                pending.Push(child);
            }
        }

        // Parents come before what they contain. The root itself stays.
        foreach (var dir in directories.Skip(1).Reverse())
        {
            if (!Directory.EnumerateFileSystemEntries(dir).Any())
                Directory.Delete(dir);
        }

        return deletedFiles;
    }

    public static void EnsureParent(string path)
    {
        var parent = Path.GetDirectoryName(path);
        if (!string.IsNullOrWhiteSpace(parent))
            Directory.CreateDirectory(parent);
    }

    public static StringComparer GetPathComparer()
        => OperatingSystem.IsWindows() ? StringComparer.OrdinalIgnoreCase : StringComparer.Ordinal;

    private static bool ShouldApplyManifestPrefix(string outRoot, string manifestPrefix)
    {
        if (string.IsNullOrWhiteSpace(manifestPrefix))
            return false;

        var normalizedOutRoot = outRoot.Replace('\\', '/').TrimEnd('/');
        var normalizedPrefix = manifestPrefix.Replace('\\', '/').Trim('/');
        var comparison = OperatingSystem.IsWindows() ? StringComparison.OrdinalIgnoreCase : StringComparison.Ordinal;

        if (string.Equals(normalizedOutRoot, normalizedPrefix, comparison))
            return false;

        return !normalizedOutRoot.EndsWith("/" + normalizedPrefix, comparison);
    }
}
