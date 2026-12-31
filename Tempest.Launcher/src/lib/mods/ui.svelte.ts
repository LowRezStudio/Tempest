import type { DependencyToInstall } from "$lib/mods/dependencies";
import type { RepoCompat } from "$lib/queries/repo";
import type { Instance } from "$lib/types/instance";
import type { ServerModStep } from "$lib/utils/serverMods";

export type ConflictModInfo = {
	ModId: string;
	ModName: string;
	ModVersion?: string;
	ConflictingFiles: string[];
	Incompatible?: boolean;
};

export type ReplaceModChoice = "cancel" | "replace" | "priority-new" | "priority-existing";

// Installs run side by side but ask their questions one at a time.
let dialogQueue: Promise<unknown> = Promise.resolve();
function nextDialog<T>(open: () => Promise<T>): Promise<T> {
	const shown = dialogQueue.then(open);
	dialogQueue = shown;
	return shown;
}

export const replaceDialogStore = $state({
	value: {
		open: false,
		modName: "",
		newModName: "",
		conflictingMods: [] as ConflictModInfo[],
		isModConflict: true,
		/** An installed mod is being turned on: the others are turned off, not removed. */
		enabling: false,
		/** Both mods can stay installed by picking priority instead of replacing. */
		supportsPriority: false,
	},
});

let activeResolver: ((value: ReplaceModChoice) => void) | undefined = undefined;

export const confirmReplaceMod = (
	modName: string,
	isModConflict = true,
	conflictingMods: ConflictModInfo[] = [],
	newModName?: string,
	enabling = false,
	supportsPriority = false,
): Promise<ReplaceModChoice> => {
	if (!isModConflict) {
		return Promise.resolve("replace");
	}
	return nextDialog(
		() =>
			new Promise<ReplaceModChoice>((resolve) => {
				replaceDialogStore.value = {
					open: true,
					modName,
					newModName: newModName ?? modName,
					conflictingMods,
					isModConflict,
					enabling,
					supportsPriority,
				};
				activeResolver = resolve;
			}),
	);
};

export const resolveReplaceMod = (value: ReplaceModChoice) => {
	const resolve = activeResolver;
	activeResolver = undefined;
	replaceDialogStore.value = {
		open: false,
		modName: "",
		newModName: "",
		conflictingMods: [],
		isModConflict: true,
		enabling: false,
		supportsPriority: false,
	};
	resolve?.(value);
};

export const unverifiedDialogStore = $state({
	value: { open: false, modName: "", signer: "", keyListOffline: false, fromRepository: false },
});

let activeUnverifiedResolver: ((value: boolean) => void) | undefined = undefined;

export const confirmUnverifiedMod = (
	modName: string,
	signer: string,
	keyListOffline: boolean,
	fromRepository = false,
): Promise<boolean> => {
	return nextDialog(
		() =>
			new Promise<boolean>((resolve) => {
				unverifiedDialogStore.value = {
					open: true,
					modName,
					signer,
					keyListOffline,
					fromRepository,
				};
				activeUnverifiedResolver = resolve;
			}),
	);
};

export const resolveUnverifiedMod = (value: boolean) => {
	const resolve = activeUnverifiedResolver;
	activeUnverifiedResolver = undefined;
	unverifiedDialogStore.value = {
		open: false,
		modName: "",
		signer: "",
		keyListOffline: false,
		fromRepository: false,
	};
	resolve?.(value);
};

export type DependenciesChoice = "install" | "skip" | "cancel";

export const dependenciesDialogStore = $state({
	value: { open: false, modName: "", items: [] as DependencyToInstall[] },
});

let activeDependenciesResolver: ((value: DependenciesChoice) => void) | undefined = undefined;

// "install" fetches the listed mods first, "skip" installs the mod alone, "cancel" stops.
export const confirmDependencies = (
	modName: string,
	items: DependencyToInstall[],
): Promise<DependenciesChoice> => {
	return nextDialog(
		() =>
			new Promise<DependenciesChoice>((resolve) => {
				dependenciesDialogStore.value = { open: true, modName, items };
				activeDependenciesResolver = resolve;
			}),
	);
};

export const resolveDependencies = (value: DependenciesChoice) => {
	const resolve = activeDependenciesResolver;
	activeDependenciesResolver = undefined;
	dependenciesDialogStore.value = { open: false, modName: "", items: [] };
	resolve?.(value);
};

export type ServerModsQuestion = {
	serverName: string;
	steps: ServerModStep[];
	/** The server can be played from another instance, so this one keeps its mods. */
	separable: boolean;
	/** That instance, when there already is one. */
	otherName?: string;
};

export type ServerModsChoice = {
	/** The changes to make, where the player may have chosen to delete a mod. */
	steps: ServerModStep[];
	separate: boolean;
};

const noServerMods = { open: false, serverName: "", steps: [], separable: false };

export const serverModsDialogStore = $state<{ value: ServerModsQuestion & { open: boolean } }>({
	value: noServerMods,
});

let activeServerModsResolver: ((value: ServerModsChoice | null) => void) | undefined = undefined;

// Resolves to null when cancelled.
export const confirmServerMods = (question: ServerModsQuestion): Promise<ServerModsChoice | null> =>
	nextDialog(
		() =>
			new Promise<ServerModsChoice | null>((resolve) => {
				serverModsDialogStore.value = { open: true, ...question };
				activeServerModsResolver = resolve;
			}),
	);

export const resolveServerMods = (value: ServerModsChoice | null) => {
	const resolve = activeServerModsResolver;
	activeServerModsResolver = undefined;
	serverModsDialogStore.value = noServerMods;
	resolve?.(value);
};

export type InstancePickerRequest = { compat: RepoCompat | null; hint?: string };

export const instancePickerStore = $state({
	value: { open: false, request: null as InstancePickerRequest | null },
});

let activePickerResolver: ((value: Instance | null) => void) | undefined = undefined;

// Resolves to null when the picker is dismissed.
export const pickCompatibleInstance = (
	request: InstancePickerRequest,
): Promise<Instance | null> => {
	activePickerResolver?.(null);
	return new Promise<Instance | null>((resolve) => {
		instancePickerStore.value = { open: true, request };
		activePickerResolver = resolve;
	});
};

export const resolvePickInstance = (value: Instance | null) => {
	const resolve = activePickerResolver;
	activePickerResolver = undefined;
	instancePickerStore.value = { open: false, request: instancePickerStore.value.request };
	resolve?.(value);
};
