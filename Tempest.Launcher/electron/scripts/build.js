// Builds the launcher's packages for this platform into ../dist. Nothing is published from here:
// release.yml does that once every platform is built, signed and checked.
import { cpSync, rmSync } from "node:fs";
import { resolve } from "node:path";
import $ from "dax";
import { checkPackages } from "./check-packages.js";

const root = resolve(import.meta.dirname, "../..");
const electronRoot = resolve(import.meta.dirname, "..");
rmSync(resolve(electronRoot, "dist"), { recursive: true, force: true });
await Promise.all([
	$`node scripts/build-cli.js`.cwd(root),
	// Not `pnpm exec`: dax can't spawn .cmd shims under paths with spaces.
	$`tsc -p tsconfig.json`.cwd(electronRoot),
	$`vite build`.cwd(root),
]);
rmSync(resolve(electronRoot, "build"), { recursive: true, force: true });
cpSync(resolve(root, "build"), resolve(electronRoot, "build"), { recursive: true });
const arch = process.platform === "darwin" ? ["--arm64"] : [];
await $`electron-builder ${arch} --publish never`.cwd(electronRoot);
checkPackages(resolve(root, "dist"));
