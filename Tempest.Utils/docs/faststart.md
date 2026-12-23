# faststart

[Agent entry point](../AGENTS.md). Source: [`src/faststart.zig`](../src/faststart.zig).

`faststart-windows_x86_64.dll` shortens the time the Paladins 8.1 Win64 client takes to reach
the login screen. The CLI injects it right after the process starts (`launch`, client only);
`--no-fast-startup` leaves it out, and so does `--no-dlls`.

Nothing in it changes what the game computes. Every patch but `scenes` either answers a question the game
asks again and again with the answer it already got, or does the same work on more threads.

## Build gating

The DLL only patches the build it was written for, checked twice:

- the CLI injects it only when the executable is 64-bit and carries the 8.1 link timestamp
  (`FastStartup.Supports`);
- the DLL checks the loaded image's timestamp and size again, and every site's expected bytes
  before it writes or detours. A site that does not match is skipped and logged.

Supporting another build means a new address table, not loosening those checks.

## Patches

Each has a name that `TEMPEST_FASTSTART_DISABLE` accepts (comma-separated, or `all`).
`discovery` is experimental: it is off unless `TEMPEST_FASTSTART_ENABLE` names it.

| Name | What it does |
| --- | --- |
| `sleeps` | Shortens four fixed waits on the startup path (voice init, thread naming, pool worker, and a 0.1 s sleep between two compiled-out calls when the audio settings are applied). |
| `login_frames` | The engine tells the login screen it is ready on frame 60. Until then the frame limiter is told there is no maximum tick rate: the same frames, without the sleeps between them. |
| `discovery` | Experimental, off by default: what a server changes in its answer arrives one start late, and never for an `http://` server or an answer over 8192 bytes, which are not refreshed. The engine's first request, to `discovery.hirez.net` (where the login servers are), is answered from the answer saved by the previous start (`%TEMP%\tempest-discovery.cache`, keyed by the full URL); a background WinHTTP request saves the current answer for the next start. Without a saved answer the game asks the server itself and its answer is saved. Later requests are untouched. |
| `browser_trust` | Coherent UI checks its host program's Authenticode signature at startup; for calls from Coherent's DLLs, `WinVerifyTrust` gets `WTD_CACHE_ONLY_URL_RETRIEVAL`, so the revocation check uses what Windows has cached instead of fetching lists over the network. The signature check itself is unchanged. |
| `rand` | Seeds OpenSSL from the system generator instead of the slow heap/process walk of `RAND_poll`. |
| `file_size` | Answers the file manager's size query with one attributes call for cooked-folder paths and bare names, and remembers each answer for 250 ms, in front of the public query too (which otherwise builds two full paths per call). While the game starts, a bare name that one listing of the working directory does not have is answered as missing without asking the file system. |
| `packages` | Remembers package names that were just looked up and not found (2 s), so the same miss is not searched thousands of times in a row. Hits are never remembered. |
| `chunks` | Keeps decompressed package chunks that are read a second time (128 MiB, least recently used out first, released after 20 s idle). Keyed by file identity, size and write time. |
| `inflate` | On a chunk the cache does not have: reads all its blocks in one read, undoes the byte mask 32 bytes at a time, and decompresses the blocks on several threads with the game's own routine. Needs `chunks`. Falls back to the game's code on anything unexpected. |
| `graphics` | Loads DXGI, D3D11 and D3D9 on a second thread while packages load, so the renderer's first calls find them ready. The display mode query is handed the Direct3D 9 object that thread made instead of creating its own. No Direct3D 11 device is made ahead: that can make the game's own attempt fail. |
| `opens` | At the async loader's two `CreateFileW` calls (profile folder first, then game folder). Logs how many opens each side took and how long. |
| `listing` | Part of `opens`: a profile-folder open is answered from a listing of that folder when the name is not in it. The listing is dropped when Windows reports a name change under the watched folder. Off under Wine outside Linux, where those reports do not exist. |
| `sounds` | Part of `opens`: a few threads open the sound packages (`.pck`) ahead and read their index; the loader is handed the open handle, for the same full path only. Unused handles are closed after 60 s. |
| `crc` | Slicing-by-8 version of the engine's memory CRC, compared against the original before it is used. |
| `byte_arrays` | An array property is read one element at a time through its inner property; for an array of plain bytes (the Flash file of every UI movie: 583 arrays, 46 MiB in a start) that is two virtual calls and a one-byte copy per byte. A byte array is read with one call: same count, same allocation through the engine's routines, same bytes from the same archive. Only while loading, only for the stock byte property without an enum, never for a byte-swapping archive. |
| `scenes` | Before the login screen is up the HUD loads all 72 menu scenes, about 2 s of Flash initialisation. Every scene the login screen is not made of (55 on a stock client: lobby pages, store, champions, battle pass, popups, ...) is held back and loaded with the game's own call and arguments from 20 frames after the login screen is ready, one a frame, or at once when the HUD asks for it by name; a request to show a scene that is still loading is made again when the scene exists. This one changes order, not results. Needs `login_frames`. |

## Environment

- `TEMPEST_FASTSTART_DISABLE=<names>`: skip those patches (for bisecting a problem).
- `TEMPEST_FASTSTART_ENABLE=<names>`: turn on those experimental patches (comma-separated).
  `TEMPEST_FASTSTART_DISABLE` wins over it.
- `TEMPEST_FASTSTART_SCENES=few`: `scenes` holds back only 23 scenes that neither the login
  screen nor the first lobby page shows (store, leaderboard, champions, battle pass, ...).
- `TEMPEST_FASTSTART_PROFILE=<seconds>`: sample the main thread every millisecond for that
  long and log counts per window (2 s, or `TEMPEST_FASTSTART_PROFILE_WINDOW=<ms>`):
  `incl`/`self` per game function (RVA); for samples outside the game, `in <module>`, `out <rva>`
  (the return address of the game's call out, or of appSleep's caller) and `by <module>+<offset>`
  (the innermost non-Windows code on the way, e.g. an injected DLL's detour; `via` for the next
  three such frames). `TEMPEST_FASTSTART_PROFILE_THREAD=busiest` samples, per window, the other
  thread that used the most CPU in the window before (the render thread while the game waits on it).
  After the inclusive list of a window comes where the time itself went, down to half a percent:
  `self` (sampled innermost in that function), `out` (waiting on or running a call out of the
  game from that return address) and `leaf` (game code without unwind data, by address).
  `TEMPEST_FASTSTART_PROFILE_FUNCTION=<rva hex>` adds `at <rva>` lines: where inside that
  function its own samples were.
- `TEMPEST_FASTSTART_TRACE=<rva hex>`: logs the game frames that called that function, for its
  first 8 calls (functions with up to four integer arguments). `TEMPEST_FASTSTART_TRACE_EVERY=<n>`
  logs every n-th call instead (up to 64 lines), and `TEMPEST_FASTSTART_TRACE_TEXT=<1-4>` adds
  that argument as UTF-16 text. A function that a patch already detours needs that patch
  disabled to be traced.

## Log

`%TEMP%\tempest-faststart.log` (in a Wine prefix: `drive_c/users/<user>/AppData/Local/Temp`).
It lists which patches went in, then cache statistics every 5 s while they change.
`login_frames: frame 60 reached <ms> after the process started` is the moment the login
screen is told it is ready.

## Measuring

Use the game's own number: the `Initial startup` line of `Launch.log`, and `UUILogin::LoginReady`
a few seconds after it, when the login screen can be used (the UI scenes load in between).
On a busy machine wall time doubles easily; the profiler's sample counts for the functions
a patch touches hold up better. Compare against
`--no-fast-startup`, alternate the runs, and use a throwaway `--homedir` so the test does
not touch a real profile:

```sh
(sleep 40; echo kill) | dotnet run --project Tempest.CLI -- launch <game> --homedir FaststartTest
(sleep 50; echo kill) | dotnet run --project Tempest.CLI -- launch <game> --homedir FaststartTest --no-fast-startup
```

A debug CLI loads the DLL from `Tempest.Utils/zig-out/bin`, a published one from its own folder.

## Adding a patch

- Tie it to expected bytes at the site, give it a disable name, and log whether it went in.
- Keep the game's results identical; when a shortcut cannot be sure, call the original.
- Leave network behaviour alone beyond `discovery` (answered from the previous start's copy
  and refreshed in the background); other requests are not ours to reorder or cache.
- Profile first (`TEMPEST_FASTSTART_PROFILE`), and keep a patch only if the alternating
  runs show it.
