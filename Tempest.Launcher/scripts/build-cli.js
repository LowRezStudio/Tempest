import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import $ from "dax";
import {
	buildFaststart,
	buildUpk,
	faststartName,
	modloader32Name,
	modloader64Name,
	upkName,
} from "./native-tools.js";
import { stampVersion } from "./stamp-version.js";

const dirname = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(dirname, "..");
const binariesDir = path.join(root, "electron", "resources", "binaries");

fs.rmSync(binariesDir, { recursive: true, force: true });
fs.mkdirSync(binariesDir, { recursive: true });

// The CLI checks mods' "tempest" version requirements against the launcher version it ships with,
// and every sidecar carries it as its product version (code signing requires one per build).
const version = JSON.parse(fs.readFileSync(path.join(root, "package.json"), "utf8")).version;

// A folder native-tools.js filled earlier (CI caches it), instead of building them here.
const prebuilt = process.env.TEMPEST_NATIVE_DIR;
if (prebuilt) {
	for (const f of [upkName, faststartName, modloader64Name, modloader32Name]) {
		const src = path.join(prebuilt, f);
		if (fs.existsSync(src)) fs.copyFileSync(src, path.join(binariesDir, f));
	}
}

// The packages for macOS are for Apple silicon, whatever Mac builds them.
const runtime = process.platform === "darwin" ? ["-r", "osx-arm64"] : [];

// The three pieces do not depend on each other and each is mostly one long
// compile job, so they run at the same time (a few cores is enough to keep
// them busy): the build takes as long as the slowest of them instead of the
// sum.
await Promise.all([
	// AOT publish, with the zig injector it ships for Wine (BuildZigInject).
	$`dotnet publish ../Tempest.CLI -c Release ${runtime} -o ${binariesDir} -p:TempestVersion=${version} -p:Version=${version}`.cwd(
		root,
	),
	...(prebuilt ? [] : [buildUpk(binariesDir), buildFaststart(binariesDir)]),
]);

for (const f of [faststartName, modloader64Name, modloader32Name]) {
	const p = path.join(binariesDir, f);
	if (fs.existsSync(p)) stampVersion(p, version);
}
if (process.platform === "win32") stampVersion(path.join(binariesDir, upkName), version);

// Rename the AOT output and drop debug symbols: the sidecar ships without them.
for (const f of fs.readdirSync(binariesDir)) {
	const lower = f.toLowerCase();
	if (lower.endsWith(".dbg") || lower.endsWith(".pdb") || lower.endsWith(".dsym")) {
		fs.rmSync(path.join(binariesDir, f), { recursive: true });
		continue;
	}
	if (lower === "tempest.cli" || lower === "tempest.cli.exe") {
		const ext = lower.endsWith(".exe") ? ".exe" : "";
		fs.renameSync(path.join(binariesDir, f), path.join(binariesDir, `tempest${ext}`));
	}
}
