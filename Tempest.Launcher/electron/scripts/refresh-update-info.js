// The Windows installer is signed after electron-builder made it (SignPath, in
// release.yml), so its bytes no longer match the latest.yml and the blockmap
// written next to it: rebuild both, or electron-updater rejects the download.
//
// Usage: node scripts/refresh-update-info.js [dist dir]
import fs from "node:fs";
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath } from "node:url";

const dirname = path.dirname(fileURLToPath(import.meta.url));
const dist = path.resolve(process.argv[2] ?? path.join(dirname, "..", "..", "dist"));

// electron-builder's own blockmap writer, so the format follows its version.
const require = createRequire(import.meta.url);
const builderRequire = createRequire(require.resolve("electron-builder"));
const { buildBlockMap } = builderRequire("app-builder-lib/out/targets/blockmap/blockmap.js");

const installers = fs.readdirSync(dist).filter((f) => f.toLowerCase().endsWith(".exe"));
if (installers.length !== 1) {
	throw new Error(`expected one installer in ${dist}, found: ${installers.join(", ") || "none"}`);
}
const installer = path.join(dist, installers[0]);
const { size, sha512 } = await buildBlockMap(installer, "gzip", `${installer}.blockmap`);

const manifest = path.join(dist, "latest.yml");
let replaced = 0;
const text = fs
	.readFileSync(manifest, "utf8")
	.replaceAll(/^(\s*(?:- )?sha512: ).*$/gm, (_, key) => (replaced++, `${key}${sha512}`))
	.replaceAll(/^(\s*(?:- )?size: ).*$/gm, (_, key) => (replaced++, `${key}${size}`));
// One file entry (sha512 and size) and the top-level sha512.
if (replaced !== 3) throw new Error(`${manifest}: unexpected layout, ${replaced} fields replaced`);
fs.writeFileSync(manifest, text);
console.log(`${installers[0]}: ${size} bytes, sha512 ${sha512}`);
