// Zip container builder for crash report archives using fflate.
import { zipSync } from "fflate";

export function buildZip(entries: { path: string; data: Uint8Array | string }[]): Uint8Array {
	const encoder = new TextEncoder();
	const files: Record<string, Uint8Array> = {};
	for (const entry of entries) {
		files[entry.path] =
			typeof entry.data === "string" ? encoder.encode(entry.data) : entry.data;
	}
	return zipSync(files, { level: 9 });
}
