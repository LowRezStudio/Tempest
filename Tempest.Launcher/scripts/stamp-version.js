// Writes the app's version into the version resource of Windows executables. Code signing
// (.signpath) wants every file to carry the version it ships with, and building it into them would
// compile them again for every release.
//
// Usage: node scripts/stamp-version.js <version> <exe or dll>...
import fs from "node:fs";
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath } from "node:url";

// The resource editor electron-builder itself uses, so it follows electron-builder's version.
const electronPackage = path.resolve(
	path.dirname(fileURLToPath(import.meta.url)),
	"../electron/package.json",
);
const builder = createRequire(electronPackage).resolve("electron-builder");
const appBuilder = createRequire(builder).resolve("app-builder-lib");
const { NtExecutable, NtExecutableResource, Resource } = createRequire(appBuilder)("resedit");

export function stampVersion(file, version) {
	const executable = NtExecutable.from(fs.readFileSync(file));
	const resources = NtExecutableResource.from(executable);
	const [info] = Resource.VersionInfo.fromEntries(resources.entries);
	if (!info) throw new Error(`${file} has no version resource`);
	// Four numbers: the version's, up to any pre-release or build suffix.
	const numbers = version.split(/[-+]/, 1)[0].split(".").map(Number);
	const [major = 0, minor = 0, patch = 0, build = 0] = numbers;
	for (const { lang, codepage } of info.getAllLanguagesForStringValues()) {
		info.setFileVersion(major, minor, patch, build, lang);
		info.setProductVersion(major, minor, patch, build, lang);
		// After the two above, which write the four numbers as text too.
		info.setStringValues({ lang, codepage }, { FileVersion: version, ProductVersion: version });
	}
	info.outputToResourceEntries(resources.entries);
	resources.outputResource(executable);
	fs.writeFileSync(file, Buffer.from(executable.generate()));
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
	const [version, ...files] = process.argv.slice(2);
	if (files.length === 0) {
		throw new Error("usage: node scripts/stamp-version.js <version> <exe or dll>...");
	}
	for (const file of files) stampVersion(file, version);
}
