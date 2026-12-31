using System.Text.Json;
using ConsoleAppFramework;

namespace Tempest.CLI.Mods;

public class InstanceResult
{
    public bool Success { get; set; }
    public string Message { get; set; } = string.Empty;
    /// <summary>The path other commands take for the new instance.</summary>
    public string? Path { get; set; }
}

internal class InstanceCommands
{
    /// <summary>Adds another instance to a game folder, with its own mods</summary>
    /// <param name="path">Path to the game folder, or to an instance of it; the new one starts with its mods</param>
    /// <param name="empty">Start without mods</param>
    /// <param name="json">Output as JSON</param>
    public Task<int> Add([Argument] string path, bool empty = false, bool json = false) => RunAsync(json, async () =>
    {
        var added = await GameInstances.AddAsync(path, empty);
        return new InstanceResult { Success = true, Message = $"Instance added. Use this path for it: {added}", Path = added };
    });

    /// <summary>Deletes an instance made with `instance add` and its mods; the game folder stays</summary>
    /// <param name="path">Path of the instance</param>
    /// <param name="json">Output as JSON</param>
    public Task<int> Remove([Argument] string path, bool json = false) => RunAsync(json, async () =>
    {
        await GameInstances.RemoveAsync(path);
        return new InstanceResult { Success = true, Message = "Instance deleted." };
    });

    /// <summary>Lists the paths of the instances made with `instance add`, one per line</summary>
    /// <param name="path">Path to the game folder</param>
    public void List([Argument] string path)
    {
        foreach (var instance in GameInstances.List(path)) Console.WriteLine(instance);
    }

    private static async Task<int> RunAsync(bool json, Func<Task<InstanceResult>> run)
    {
        InstanceResult result;
        try { result = await run(); }
        catch (Exception ex) { result = new InstanceResult { Message = ex.Message }; }

        if (json) Console.WriteLine(JsonSerializer.Serialize(result, ModSourceGenerationContext.Default.InstanceResult));
        else if (result.Success) Console.WriteLine(result.Message);
        else await Console.Error.WriteLineAsync($"Error: {result.Message}");
        return result.Success ? 0 : 1;
    }
}
