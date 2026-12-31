namespace Tempest.CLI.Mods;

/// <summary>
/// Several instances of one game folder. The first keeps its mods in the game folder's <c>.tempest</c>,
/// each other one in the <c>.tempest</c> of its own <c>&lt;game&gt;/.tempest/instances/&lt;id&gt;</c>, which is
/// the path commands take for it. All of them load by V3 only: V2 changes the files they share.
/// </summary>
public static class GameInstances
{
    private static string InstancesDirectory(string resolvedGame) => Path.Combine(resolvedGame, ".tempest", "instances");

    /// <summary>The folder whose <c>.tempest</c> holds the mods of the instance at <paramref name="path"/>.</summary>
    public static string ModsRoot(string path)
    {
        var game = GameFolderResolver.Resolve(path);
        var instances = InstancesDirectory(game);
        var relative = Path.GetRelativePath(instances, Path.GetFullPath(path));
        return GamePath.IsOutside(relative) ? game : Path.Combine(instances, relative.Split(Path.DirectorySeparatorChar)[0]);
    }

    /// <summary>The paths of the instances <see cref="AddAsync"/> made in the game folder of <paramref name="path"/>.</summary>
    public static string[] List(string path)
    {
        var instances = InstancesDirectory(GameFolderResolver.Resolve(path));
        if (!Directory.Exists(instances)) return [];
        return [.. Directory.EnumerateDirectories(instances)
            .Where(root => File.Exists(Path.Combine(TempestPathUtility.GetLocalModsDirectory(root), "mods.json")))];
    }

    /// <summary>Whether the instance at <paramref name="path"/> shares its game folder with another one.</summary>
    public static bool IsShared(string path) =>
        ModsRoot(path) != GameFolderResolver.Resolve(path) || List(path).Length > 0;

    /// <summary>Refuses what would write into a game folder several instances share.</summary>
    internal static void EnsureLeavesGameFilesAlone(string path, IModInstaller installer)
    {
        if (installer is ModV3Installer || !IsShared(path)) return;
        throw new InvalidOperationException("This mod would change the game's own files, which several instances share here. Only .tempest mods in the V3 storage format can be installed.");
    }

    /// <summary>Adds an instance to a game folder.</summary>
    /// <param name="path">The game folder, or another instance of it, whose mods the new one starts with</param>
    /// <param name="empty">Start without mods instead</param>
    /// <returns>The path of the new instance.</returns>
    public static async Task<string> AddAsync(string path, bool empty = false)
    {
        using var modLock = await ModLock.AcquireAsync(path);
        var mods = ModCommands.LoadMetadata(path);
        if (mods.Any(m => !m.IsV3))
            throw new InvalidOperationException("Some mods of this instance change the game's own files, so another instance would get them too. Move them to the V3 storage format first.");
        if (empty) mods = [];

        var root = Path.Combine(InstancesDirectory(GameFolderResolver.Resolve(path)), Guid.NewGuid().ToString("N")[..8]);
        try
        {
            await ModStore.AddReferencesAsync(mods.Select(m => m.StoreKey), root);
            ModCommands.SaveMetadata(root, mods);
            await V3Resolver.ResolveAndReportAsync(root, requireSuccess: true, installedMods: mods);
        }
        catch
        {
            await RemoveAsync(root);
            throw;
        }
        return root;
    }

    /// <summary>Deletes an instance that <see cref="AddAsync"/> made, with its mods; the game folder stays.</summary>
    public static async Task RemoveAsync(string path)
    {
        var game = GameFolderResolver.Resolve(path);
        var root = ModsRoot(path);
        if (root == game) throw new InvalidOperationException("This is the game folder itself, not another instance of it.");

        List<string> storeKeys;
        using (await ModLock.AcquireAsync(root))
            storeKeys = ModCommands.LoadMetadata(root).Select(m => m.StoreKey).ToList();
        var targets = V3Resolver.ReadManifestTargets(root).Values.ToList();
        Directory.Delete(root, recursive: true);
        foreach (var key in storeKeys) await ModStore.RemoveReferenceAndMaybePruneAsync(key, root);
        await ModStore.PruneUnreferencedCachePathsAsync(targets, game);
    }
}
