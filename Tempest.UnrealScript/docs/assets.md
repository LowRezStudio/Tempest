# UnrealScript: assets

[Agent entry point](../AGENTS.md). Read only the sections relevant to the task.

Paths in this reference retain their original project/repository context; verify details against
current sources.

## Asset layer (`tempest-assets`, CLI `upk`)

```bash
upk info|ls <pkg> [filter]                    tables (lazy: only the header chunk is expanded)
upk dump <pkg> [<idx|path>] [-I cooked-dir]   typed properties of one export (or all)
upk extract <pkg> <idx|path> <out>            raw payload of one export
upk compress|decompress <pkg> <out> [--obscure]   rewrite LZO-compressed (cooker chunks) / uncompressed
upk is-compressed <pkg>                       `true`/`false`: whether it is stored LZO-compressed (the launcher's check)
upk verify <dir|pkg>... [-I dir] [-j N] [--classes] [--compressed] [-v]   (just upk-verify <dir>)
upk imagediff <pkg>                           where a rebuilt image / recompressed file first differs
upk texture|swf|sound|mesh ...                asset commands (see topic references in ../AGENTS.md)
upk prop get|set, obj rename|delete|copy, deps, mod-dir   editing (see editing.md)
upk server strip <dir> ...                    client cook -> server cook (below)
upk live baseline|changes                     state of the movie packages for the hot reload mod (see hot-reload.md)
upk shaders <pkg> [material] [--check [--constants]] [--wgsl <vf> <vs type> <ps type>]   shader caches (below)
```

How an export is read (`object.rs`): class resolved by name in the `ClassDb` (content packages store
every name lowercased; script packages keep case, so all lookups are case-insensitive);
`UObject::Serialize` prefix via `tempest_unrealscript::objects::read_object_header` (`FStateFrame`
when `RF_HasStack`, `UComponent::PreSerialize` for non-CDO components with `TemplateName` only when
the object or an outer is a CDO, `NetIndex`); tagged properties decoded against the class
(`value.rs`); everything after is the class's native payload, kept verbatim until a serializer for
that class exists. `UDominant{Directional,Spot}LightComponent` write `TArray<WORD>
DominantLightShadowMap` *before* `Super::Serialize` (empty on client packages, populated on server
test maps).

Values: the decoder is self-checking — every tag is re-encoded and compared with the original bytes;
anything that differs or cannot be typed (unknown struct, map property) stays `Value::Raw`, so the
object round-trips regardless and the verify report counts it as "partial". Binary
(`STRUCT_Immutable`, or `ImmutableWhenCooked` on cooked packages) struct members follow
`PropertyLink` order and `ShouldSerializeValue` (native never, transient only for CDOs, deprecated
and non-bool editor-only never on cooked data). Byte enums are `FName`s when the tag or the property
definition names an enum.

### Textures

- `UTexture2D::Serialize` = `SourceArt` bulk, `Mips` (count, then per mip: bulk header `flags,
  count, size on disk, offset`, inline payload when neither separate nor unused, then `SizeX`,
  `SizeY`), `TextureFileCacheGuid`, `CachedPVRTCMips`, `CachedFlashMipsMaxResolution`,
  `CachedATITCMips`, `CachedFlashMips` bulk, `CachedETCMips`; `ULightMapTexture2D` appends
  `LightmapFlags` (u32). Cooked inline bulk data has `offset == -1` (the cooker skips the
  write-back; the loader substitutes `Tell()`).
- Streamed mips carry flags `0x111` (separate | merged-file | LZO) with zero size/offset:
  `TextureFileCacheName` is the placeholder `Automated`, and `MergedFileIndexCache.bin` maps
  `MD5(upper-case engine path)` + mip index → `(size, offset, size on disk, file GUID)` and file
  GUID → `.tfc` name (`FMergedFileIndexCache`, `UObject::GetGuidFromPathName`). The engine path of
  an object copied into a seek-free package is its forced-export path (outermost `Package` export),
  not `<File>.<path>`. The `*PATCH.tfc` files are ordinary caches that the index points into.
  Payloads in the caches are plain LZO chunks (not XOR-obscured); the top mips of many textures are
  `unused` (stripped by LOD).
- `import` writes every mip inline (uncompressed, like the cooker's inline mips) so a modded package
  needs no cache or index change, sets `NeverStream`, `MipTailBaseIdx`, sizes, `Format`, drops
  `FirstResourceMemMip` and the export's summary pre-allocation entry (console RHIs only). Mip
  policy follows the texture (`--mips`/`--no-mips` override). **Not yet confirmed in the running
  game** — the first in-game test of an imported texture is still to do.

### Client build → server build (`server.rs`)

`upk server strip <cooked-dir> -o <out-dir>` keeps every object table entry but strips what a
dedicated server never reads:

| object | stripped |
| --- | --- |
| `Texture2D`, `Texture`, `TextureMovie` | mips and mip caches, source art, `FirstResourceMemMip` (as the cook does) |
| `SkeletalMesh` | per-LOD GPU vertex/colour buffers, indices, chunk vertices, influences, adjacency (`mesh::Layout::server`); skeleton, bones, sockets and bounds stay |
| `StaticMesh` | same GPU buffers and render data; the source model stays |
| `StaticMeshComponent` | light map, vertex colours |
| `SoundNodeWave` | audio bulk (`SoundCue` holds no audio and is kept unchanged) |
| `ShaderCache` | removed (references cleared) everywhere but `Engine.upk` and `Startup.upk` |

Shader maps are the one kind of render data a server build keeps: the client executable resolves
the maps of its default and debug materials (`EngineMaterials.DefaultMaterial`,
`EngineDebugMaterials.LevelColorationLitMaterial`, …) before the first frame and aborts with
`Failed to find shader map for default material …` without them. Those materials live in `Engine.upk`
and `Startup.upk`, so those two packages keep their `ShaderCache` exports and every other package
loses them. The compiled shader *files* (`ShaderCodeStorage-*.bin`, `GlobalShaderCache-*.bin`,
`PersistentCookerShaderData.bin`) are still left out — nothing reads them.

Levels, BSP/brush models, collision, nav mesh, animations, Kismet, classes, materials and every
object *index* stay byte-identical.

Package membership follows the content: packages only a screen loads are dropped by default —
`UI`, `LOBBY`, `TRANS` (transition), `SPECTATOR`, `SPRAY`, `EMOTE`, `ANNOUNCER`, `VOX`
(voice lines), `VGS`, `DEATHSTAMP` as a whole part of the name between underscores, plus the stock
names that join such a word to another (`CLIENT_ONLY_JOINED`): a word inside another one (`Ruins`
holds `ui`) drops nothing, and neither does any word in a map's name (`…_P`). The CLI has the same
rule for the files of a mod (`Tempest.CLI/Server/ServerContent.cs`); both are tested with
`data/client-only-packages.txt`, so change them together. Maps (`LobbyMap…` is a map, not a menu), `GuidCache` and
the engine's preloaded script packages (`Core`, `Engine`, `Startup`, `GFxUI`, `IpDrv`,
`GameFramework`, `PlatformCommon`, `WinDrv`, `Vivox`, `TgGame`, `TgClient`, `BattleGame`,
`BattleClient`, `TgGameContent`) stay. `--keep-client-only` disables the rule; `--keep-from <dir>`,
`--keep <name>` and `--drop <pattern>` are the explicit overrides. Each package is read back after
writing and copied unchanged if it does not verify; `--in-place` converts a tree where it is.

`tempest server strip <install> <out-dir>` assembles a whole install: it copies the executable and
libraries, writes the converted packages into `ChaosGame/CookedPCConsole`, keeps `assembly.dat`,
`behavior_trees.dat` and the merged texture index `MergedFileIndexCache.bin` (metadata the older
builds abort without), and leaves out the mip and audio bulk it points at (`*.tfc`, `*.pck`), the
client's compiled shader code and shader-cache list (above), plus the client-only executables,
libraries, localizations and console bundles. It also creates `ChaosGame/CookedPCServer` with a note in it:
that folder tells the launcher the packages are in the server form, so it adds
`-seekfreeloadingserver` on top of the console switch the executable needs for its folder and the
client form of its script properties. The launcher reads the same from `server-report.json` beside
`ChaosGame/`, so an empty-looking folder that gets deleted does not turn the tree back into a client
one (`rigby restore --server` marks restored trees the same way).

### UI movies, sounds, fonts

- `SwfMovie` (`GFxRawData`) has no native payload: the compiled movie is the script property
  `RawData` (`array<byte>`, a `GFX`/`CFX` file). `upk swf export|import` reads/replaces it (import
  accepts GFx or plain SWF).
- `AkBank` / `AkEvent` (Wwise) are property-only objects; the audio lives in the `.pck`/`.bnk` Wwise
  files beside the packages, outside this library's scope.
- `USoundNodeWave::Serialize` at version 893 is nine bulk members in order: RawData,
  CompressedPCData, Xbox360, PS3, WiiU, IPhone, Flash, two more platforms at +0x1a0/+0x308 (names
  guessed, the DWARF has none). PC audio is Ogg Vorbis stored raw inline. `upk sound export|import`
  extracts/replaces it and import updates `Duration`, `NumChannels`, `SampleRate`, `RawPCMDataSize`
  from the Ogg headers. Not confirmed in game yet.
- `UFont`/`UMultiFont`: `TMap<WORD,WORD> CharRemap` after the properties. `USoundCue`:
  `TMap<USoundNode*, FSoundNodeEditorData>` (empty when cooked). `UObjectRedirector`: one object
  index. `UGuidCache`: `TMap<FName, FGuid>`. `UShadowMap1D`: `TArray<float>` samples + `LightGuid`
  (4-byte samples in this build, not the 2-byte quantised struct of the source tree).

### Animations, lighting, BSP, levels, materials

- `TTransArray<T>` (`ULevelBase::Actors`, `UModel::Surfs`) serialises its **owner object index
  before the array**; `UPolys` writes `DbNum, DbMax, Owner` by hand.
- `FLightMap*` is polymorphic: a `DWORD` type (0 none, 1 `FLightMap1D`, 2 `FLightMap2D`) then the
  payload. `NUM_STORED_LIGHTMAP_COEF` is 3 (two directional + one simple).
- `FStaticMeshComponentLODInfo` at 893: shadow maps, shadow vertex buffers, light map,
  `bLoadVertexColorData` byte + `FColorVertexBuffer`, `PaintedVertices`. `tgstaticmeshcomponent` and
  the other Hi-Rez subclasses add nothing.
- Materials: Hi-Rez's build has **three** material quality levels (quality mask 7), not the two of
  the source; `FMaterialResource` at 893 carries no uniform expressions (they live in the shader
  cache). `UMaterialInstance` has a payload only when `bHasStaticPermutationResource` is set.
- `AInstancedFoliageActor` (Hi-Rez) appends a `StreamGroups` array when
  `StreamingSerializationVersion == 1`; always empty in shipped maps, kept raw. `AHavokNavMeshActor`
  / `UHavokNavMeshGrid` are one bulk-data member each (Havok AI stream, opaque).
- `ULevel::Serialize` includes the APEX cached-data block (`DWORD` size + bytes), cached PhysX
  stores, the precomputed light volume, visibility buckets and the volume distance field, all as in
  the source.

### Shader caches and game shaders (`shadercache.rs`, `d3d9.rs`, `material_shader.rs`)

Cooked materials keep only their parameter expressions, not the graph: a preview that looks like the
game must run the game's compiled shaders. Every seek-free package has `ShaderCache` exports (one per
platform: 0 is PC Direct3D 9 SM3, 4 is SM5) listing its shaders by id and its material shader maps;
Hi-Rez moved the bytecode out to `ShaderCodeStorage-PC-D3D-SM3[-PATCH].bin` (version 2: an index of
(guid, chunk, offset, size), LZO chunks; the patch file wins; each blob has 4 bytes before the
version token). A cache's shader records keep a relative skip offset after the 20-byte hash; a
material shader map's skip offset is checked against what was read.

- Shader maps are found by **key** (`FMaterialShaderMap::FindId`): base material id plus the static
  switch / mask / normal settings, compared by name. Instances with the same static parameters share
  one map, which keeps the `MaterialId` of whichever was compiled first, so the id is not a lookup
  key. A base material's own map has its resource id. Search the object's package, then each
  package of its parent chain (`Startup.upk` holds shared masters).
- **Copies bring their shader maps** (`shadercache::copy_maps`, called by `Editor::copy_from` /
  `replace_with`; `upk shaders adopt <pkg> <src> -o <out>` does it for materials copied earlier). A
  material copied to a package whose cache has no map for it is drawn with the default material
  unless the package it came from happens to be loaded. A copied `Material` brings every map
  compiled from it (its own and the static permutations `src` has), an instance with static
  parameters its own, for each platform; a package without a cache gets one (the SM5 cache is an
  inner object of the SM3 one). Entries move as bytes: every skip offset in the game's 993 packages
  is relative, and the only package-dependent bytes are names, namely the ones the reader meets
  (`Reader::log_names`) plus the vertex factory type in a mesh shader's parameters
  (`FVertexFactoryParameterRef`: name, 20-byte source hash, skip offset; the landscape decal
  factory has a 1 before the offset), which sits at a type-dependent position and is recognised
  (the hash is what tells one: zeros pass for an offset and parameters are small numbers, so the
  20 bytes must be dense like a SHA-1).
  Checked by the ignored test `shadercache::sweep` over every shader the game stores in more than
  one package (1.48 million repeats): nothing else differs. Not verified in game.
- **Shaders of our own** (`shader_patch.rs`, `shadercache::derive_maps`, `Editor::stage_material`,
  `upk shaders stage <pkg> <material> tint|solid r g b -o <out>`). The game ships no shader sources
  (`Engine/Shaders` is 436 compiled binaries), so a new look is a compiled shader changed on the
  bytecode: the pixel shader's colour output (`oC0` / `o0`) is redirected to a spare temporary, a
  stage works on it, the result is written out. `ps_3_0` gets a `def` and the tail before `end`;
  `DXBC` gets `dcl_temps` raised and the tail before each `ret`, with the chunk table and the
  checksum redone (MD5 rounds with the container's padding; it agrees with all 5,852 SM5 blobs
  of a champion package). The new shader is a copy of its model's record with a new id and the
  bytecode **inline** (`FShader::Serialize` keeps a `Code` array, empty in the game's records; a
  code storage blob is the instruction count then that code), listed by a copy of the material's
  maps under a new base material id, which the material's resources (and the static parameter
  sets of its instances in the package) take: the original's maps exist in other loaded packages
  and the first registered wins. Every base pass pixel shader of a champion package takes a
  stage and parses again (1,207 SM3, 2,845 SM5). **Not verified in game**: that the client reads
  inline code is read off the engine's loading code, not seen running.
- `FUniformExpressionSet` (pixel vectors, scalars, 2D textures; cube textures; vertex, hull, domain)
  is in the map, not in `FMaterialResource`. Constants are bound by `CTAB` name:
  `UniformPixelVector_N` (vector expression N), `UniformPixelScalars_N` (scalars 4N..4N+3),
  `PixelTexture2D_N` (texture expression N: a parameter the instance chain may override, else
  `UniformExpressionTextures[index]` of the resource).
- `d3d9.rs` parses `vs_3_0`/`ps_3_0` (CTAB, `dcl`, `def*`) and translates a pair to one WGSL
  module. Every pair of the 8.1 caches tried (6,785 over three packages) passes naga validation.
  Matrices: register `k` holds row `k` of the engine's row-vector matrix (glam column `k`).
  `FLocalVertexFactory` feeds `TANGENT0`/`NORMAL0` as raw `UBYTE4` (0..255; the shader unpacks),
  `NORMAL0.w` is the basis sign; binormal = `cross(N, T) * w`.
- Neutral renderer constants: `SharedFogParameter1` (layered fog start distance) far away, or the
  translucent base pass's fog transmittance is 0 (black); `LightPositionAndInvRadius` = (direction
  to the light, 0) for a directional light; `DiffuseOverrideParameter` /
  `SpecularOverrideParameter` = (0, 0, 0, 1); `WorldIncidentLighting[0].xyz` is the SH constant
  term of R, G, B (scaled by sqrt(π)/2 in the shader). Driven at run time, not by the material:
  `SelectionGlow_Fade` (`TgSkeletalMeshActor_Lobby` fades the lobby's cyan `LobbyGlow` in for 0.6
  s when a champion is picked; 0 at rest, while the material default 1 is full glow).
- `material.gameShader {path, index, textureSize?, section?, lod?, materials?, resolveOnly?}` returns
  the base pass pair of `FLocalVertexFactory` (directional light + sky light policy, else SH light,
  which level materials compiled for light maps have, else no light map); `materials` are a placed
  component's slot overrides (as `mesh.preview` takes them), `resolveOnly` answers only
  `materialPath` as WGSL with its
  constants, uniform expressions (JSON, `UniformExpr::to_json`), samplers with PNGs and sRGB flags
  (a `TextureCube` as `faces`: six PNGs, FacePosX…FaceNegZ; each sampler's `expression` names the
  material's texture parameter), blend mode and parameters. For a mesh, `section` names the material. Skeletal meshes are drawn
  with the local vertex factory's shaders over CPU-skinned vertices (every material tried has them).

### Particle systems (`particle.rs`)

Cooked `ParticleSystem` → `ParticleSpriteEmitter.LODLevels[]` → `ParticleLODLevel { RequiredModule,
SpawnModule, TypeDataModule, Modules[] }`; every `Distribution*` object is gone and each module
property of type `RawDistributionFloat/Vector` is a tagged struct `{ Distribution = None, Op,
LookupTableNumElements, LookupTableChunkSize, LookupTable, LookupTableTimeScale,
LookupTableStartTime }` holding what the curve evaluated to: `LookupTable[0..2]` are the min and
max, then entries of `ChunkSize` floats (`NumElements` values of `ChunkSize / NumElements`
components; two values when `Op` is random (1) or extreme (2)), entry `i` at time `StartTime + i /
TimeScale`, lerped (`FRawDistribution::GetEntry`). Objects only serialise what differs from the
class default object, and the cooked CDOs (`Engine.upk`, `Default__ParticleModuleSpawn` …) carry
complete baked tables (e.g. `RateScale` = 1, `Op` = 1), so an absent table or member means the
CDO's: `serve.rs` merges them (`cdo_distributions`, child class first) into the JSON the Studio
simulates. `particle::set_distribution` writes a table (and header fields) into the instance;
`set_member` matches struct members case-insensitively because content packages lower-case their
names (a case-sensitive match used to append a duplicate member). The Studio's simulation and curve
editor are `Tempest.Studio/src/lib/studio/particles.ts`, `ParticlePreview.svelte`,
`CurveEditor.svelte`; mesh emitters reuse `mesh.preview`.

### Wwise audio (`wwise/`, `audio.rs`)

Paladins plays its sounds through Wwise: the `AkEvent`/`AkBank` exports are name stubs, the audio
sits in 584 `WWB_*.pck` + `Init.pck` file packages (`AKPK` v1) holding soundbanks (`BKHD` version
120 = Wwise 2019) with embedded media and streamed media, all Wwise Vorbis (43 489 files, one
container layout: 66-byte `fmt`, no `vorb` chunk, 2-byte packet headers, external codebooks, mod
packets; 196 carry a seek table). Ids are FNV-1 of lower-case names (`wwb_pc_khan` → bank id and
`WWB_PC_Khan.pck`; event names from the AkEvent exports). `upk wwise
ls|event|names|export|import|convert|rewrite` is the CLI; the Studio methods are
`wwise.{packages,open,preview,export,import,replacePcm,forObject,owners}` and `sound.replacePcm`.
Localized banks (every `WWB_VOX_*`/`WWB_VGS_*`, the announcers: 677 files) and 4 `WW_*` packages
live in the language folder `CookedPCConsole/English(US)/`, some banks with an empty package of the
same name in `CookedPCConsole`. The server reads the workspace folder with its subfolders
(`folder.rs`: `.upk`/`.u` for the package list, lookups by name and the object path index, `.pck`,
`.tfc`; hidden folders such as `.tempest/` left out; listings carry `folder`, the subfolder).
`wwise.packages` leaves those empty packages out; `wwise.forObject` prefers a subfolder's package
that holds the bank, as Wwise opens a bank as localized first. Edits keep the file's path, so a mod's
entry targets `ChaosGame/CookedPCConsole/English(US)/<file>`.

Converting: `vorbis::wem_to_ogg` is ww2ogg's algorithm (codebooks rebuilt from the library,
floors/residues/mappings/modes expanded, audio packets given back their type bit and window flags;
pages get real granule positions, which ww2ogg leaves at 0). `vorbis::ogg_to_wem` is the inverse and
only accepts streams whose codebooks are all in the library, i.e. encoded by the aoTuV flavour of
libvorbis (what `audio::encode_ogg` is). The header fields were learned from the game's files:
`uHashCodebook` = FNV-1 of the setup packet (verified on all six setups the game uses),
`dwDecodeAllocSize`/`dwDecodeX64AllocSize` are per setup (copied when the hash matches a known one,
else the largest pair), the channel config is `mask << 12 | 1 << 8 | channels`. Encoding mono at
quality 0.7 or 0.8 reproduces the game's own mono setups byte for byte (hashes 46ffffe1 / 5921d930);
the stereo setups are not reproduced at any quality (a different encoder configuration), so stereo
replacements get their own hash. Whether the game plays replaced media has not been tested in game
yet. Every pck re-serialises byte-identically (`upk wwise rewrite`); a bank's `DIDX`/`DATA` are
rebuilt 16-byte aligned on replace and each sound/music-track source of the media gets the new
in-memory size. Container children are found by scanning for the parent id in candidate objects of
the kinds that node may contain (`NodeBaseParams` is not parsed).

Why a sound plays (`bnk::event_sounds`, `upk wwise event`): a container's children list is found by
content (a count and ascending ids of objects naming the container as parent) instead of parsing
`NodeBaseParams`; after it, a layer container's crossfades (`rtpcID` + per-child curve: audible
range) and a switch container's state → children groups (group id 10 bytes before the list). Each
source gets its conditions: random/sequence variant `k of n`, crossfade, switch state. Paladins'
voice lines cross on `IsFriendlyWithLocalPawn` (317 of 407 layer containers): ≥ 0.75 is what the
player and allies hear, below is the enemies' line, so an ultimate's two media are its ally and enemy
lines. `wwise/names.rs` holds the parameter, switch and state names matched to their FNV hashes from
the game's strings (exe, every package's name table, the assembly) and pairs of their words (the
`words.py` approach of bnnm's wwiser-utils, whose lists have no Paladins file and no licence: names
only, none copied); `upk wwise names <dir>` lists the ids in use, named or not (unnamed: a few
switch groups, among them the Friendly/Enemy/Local one). Media have no recoverable names (Wwise
numbers them; only the unshipped `SoundbanksInfo.xml` maps them). `names::event_title` reads an event
name in words (owner tokens and codes dropped, run-together words split with the labels' words).

Who plays what (`mcts/sounds.rs`, `wwise.owners`): FX rows carry `AK_EVENT_RES_ID` (the event's
resource path, `WW_PC_Nyx.Nyx_SP_…_Play`, in bank `WWB_PC_Nyx`); rows reach FX through any `*FX_ID`
(not a skin's `FROM_FX_ID`), meshes (`*ASM_ID`, whose `DATA_SET_ASM_MESH_FXS` rows name the device
slot), effect groups, projectiles and deployables. Champions (Champion Vendor 475) are walked from
the bot row, its devices and its skins (`DATA_SET_SKIN_FX_XREF`: a skin bank's suffix gets the
skin's name, also for its voice banks); items with no champion (sprays) on their own. A champion's
files: every `.pck` named after its ability banks (Pip's are `Alchemist`) or its most used weapon
bank, plus only its events of other files. `wwise.open {banks: [{path, only}], labels, owner}` opens
such a set; `labels` adds each event's `fx`, `part` (ability, card, skin), `owner`, the owner's own
first, a `_1p_` event its twin's.
