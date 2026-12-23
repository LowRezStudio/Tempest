// Fails when installed launchers could not update to, or from, the packages in a folder:
//   - an unpacked app without resources/app-update.yml never finds a new version (the Windows
//     v1.6.7 and v1.6.8 shipped like that)
//   - electron-updater refuses a download that does not match its latest*.yml
//
// Usage: node scripts/check-packages.js [dist dir]
import { createHash } from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

export function checkPackages(dist) {
	const names = fs.readdirSync(dist);

	const unpacked = names.flatMap((name) => {
		if (/^(win|linux)(-\w+)?-unpacked$/.test(name)) return [path.join(name, "resources")];
		if (!/^mac(-\w+)?$/.test(name)) return [];
		return fs
			.readdirSync(path.join(dist, name))
			.filter((f) => f.endsWith(".app"))
			.map((app) => path.join(name, app, "Contents", "Resources"));
	});
	for (const resources of unpacked) {
		if (!fs.existsSync(path.join(dist, resources, "app-update.yml"))) {
			throw new Error(
				`${resources} has no app-update.yml: this build could never update itself`,
			);
		}
	}

	const manifests = names.filter((f) => /^latest.*\.yml$/.test(f));
	if (manifests.length === 0) throw new Error(`no latest*.yml in ${dist}`);
	for (const manifest of manifests) {
		const text = fs.readFileSync(path.join(dist, manifest), "utf8");
		const files = [...text.matchAll(/- url: (.+)\r?\n\s+sha512: (.+)\r?\n\s+size: (\d+)/g)];
		if (files.length === 0) throw new Error(`${manifest} lists no files`);
		for (const [, url, sha512, size] of files) {
			// Published names have dashes where electron-builder's own have spaces.
			const name = names.find((f) => f.replaceAll(" ", "-") === url);
			if (!name) throw new Error(`${manifest} lists ${url}, which is not there`);
			const data = fs.readFileSync(path.join(dist, name));
			const actual = createHash("sha512").update(data).digest("base64");
			if (data.length !== Number(size) || actual !== sha512) {
				throw new Error(`${name} does not match ${manifest}`);
			}
			console.log(`${manifest}: ${name} matches`);
		}
	}
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
	const dirname = path.dirname(fileURLToPath(import.meta.url));
	checkPackages(path.resolve(process.argv[2] ?? path.join(dirname, "..", "..", "dist")));
}
