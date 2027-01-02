import fs from "node:fs";
import path from "node:path";
import { app } from "electron";

export type WindowPrefs = {
	customTitlebar: boolean;
};

const DEFAULT_PREFS: WindowPrefs = { customTitlebar: true };

const prefsPath = () => path.join(app.getPath("userData"), "window-prefs.json");

let activeCustomTitlebar = DEFAULT_PREFS.customTitlebar;

export function getActiveCustomTitlebar(): boolean {
	return activeCustomTitlebar;
}

export function setActiveCustomTitlebar(enabled: boolean): void {
	activeCustomTitlebar = enabled;
}

export function readWindowPrefs(): WindowPrefs {
	try {
		const raw = fs.readFileSync(prefsPath(), "utf8");
		const parsed = JSON.parse(raw) as Partial<WindowPrefs>;
		return {
			customTitlebar:
				typeof parsed.customTitlebar === "boolean"
					? parsed.customTitlebar
					: DEFAULT_PREFS.customTitlebar,
		};
	} catch {
		return { ...DEFAULT_PREFS };
	}
}

export async function writeWindowPrefs(prefs: WindowPrefs): Promise<void> {
	const target = prefsPath();
	await fs.promises.mkdir(path.dirname(target), { recursive: true });
	await fs.promises.writeFile(target, JSON.stringify(prefs, null, 2), "utf8");
}
