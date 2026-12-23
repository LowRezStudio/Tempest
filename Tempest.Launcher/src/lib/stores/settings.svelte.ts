import { invoke } from "$lib/platform/api";
import { persistedState } from "./persisted.svelte";

export const username = persistedState<string>("username", "Player");
export const onboardingCompleted = persistedState<boolean>("onboardingCompleted", false);
/** The mod repository the Browse tab, update checks and tempest:// links use. */
export const modRepositoryURL = persistedState<string>(
	"modRepositoryURL",
	"https://mods.lowrezstudio.com",
);
export type Theme = "system" | "mocha" | "latte" | "legacy" | "custom";
export const theme = persistedState<Theme>("theme", "system");
export const customThemeCSS = persistedState<string>("customThemeCSS", "");
export const pinnedBackground = persistedState<string | undefined>("pinnedBackground", undefined);
export const seasonalEffects = persistedState<boolean>("seasonalEffects", false);
export const winePath = persistedState<string | undefined>("winePath", undefined);
export type WineRuntimeSetting = "auto" | "wine" | "proton";
export const wineRuntime = persistedState<WineRuntimeSetting>("wineRuntime", "auto");
export const protonPath = persistedState<string | undefined>("protonPath", undefined);
export const useSteamRuntime = persistedState<boolean>("useSteamRuntime", true);
export const useGamescope = persistedState<boolean>("useGamescope", false);
export const gamescopeArgs = persistedState<string>("gamescopeArgs", "-f --force-grab-cursor");
export const modDeveloper = persistedState<boolean>("modDeveloper", false);
export const autoInstallModUpdates = persistedState<boolean>("autoInstallModUpdates", true);
export const openSslCapFix = persistedState<boolean>("openSslCapFix", true);
/** Inject faststart, the startup fixes for the 8.1 Win64 client (`--no-fast-startup` when off). */
export const fastStartup = persistedState<boolean>("fastStartup", true);
/** faststart patches left out, by their `TEMPEST_FASTSTART_DISABLE` names. */
export const fastStartupDisabled = persistedState<string[]>("fastStartupDisabled", []);
/** Experimental faststart patches switched on, by their `TEMPEST_FASTSTART_ENABLE` names. */
export const fastStartupExperimental = persistedState<string[]>("fastStartupExperimental", []);
/** Whether the mod cooker's first-run setup wizard (key + API key) was completed or dismissed. */
export const cookerOnboarded = persistedState<boolean>("cookerOnboarded", false);

const getDefaultInstancePath = (): Promise<string> => invoke("app:default-instance-path");

export const defaultInstancePath = persistedState<string | undefined>(
	"defaultInstancePath",
	undefined,
);

if (typeof window !== "undefined") {
	if (!defaultInstancePath.get()) {
		void getDefaultInstancePath().then((p) => {
			defaultInstancePath.set(p);
		});
	}
}
