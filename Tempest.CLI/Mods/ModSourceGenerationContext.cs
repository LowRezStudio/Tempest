using System.Text.Json.Serialization;

namespace Tempest.CLI.Mods;

[JsonSerializable(typeof(ModRecord))]
[JsonSerializable(typeof(ModAuthor))]
[JsonSerializable(typeof(List<ModAuthor>))]
[JsonSerializable(typeof(ModInstallResult))]
[JsonSerializable(typeof(ModUpgradeResult))]
[JsonSerializable(typeof(ModCheckResult))]
[JsonSerializable(typeof(ModConflictInfo))]
[JsonSerializable(typeof(List<ModConflictInfo>))]
[JsonSerializable(typeof(ModListResult))]
[JsonSerializable(typeof(ModReorderResult))]
[JsonSerializable(typeof(ModBulkResult))]
[JsonSerializable(typeof(ModMigrationResult))]
[JsonSerializable(typeof(ModV3StatusResult))]
[JsonSerializable(typeof(ModStorePruneResult))]
[JsonSerializable(typeof(InstanceResult))]
[JsonSerializable(typeof(List<ModRecord>))]
[JsonSerializable(typeof(ModDependency))]
[JsonSerializable(typeof(List<ModDependency>))]
internal partial class ModSourceGenerationContext : JsonSerializerContext
{
}
