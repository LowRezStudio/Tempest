import { preparedInstances } from "$lib/stores/instance.svelte";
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

export type ReplaceModContext = {
	gamePath?: string;
	newModId?: string;
	newModVersion?: string;
	newModAuthor?: string;
	newModIcon?: string | null;
};

export type UnverifiedModContext = {
	gamePath?: string;
	modId?: string;
	modVersion?: string;
	modAuthor?: string;
	modIcon?: string | null;
};

export type DependenciesContext = {
	gamePath?: string;
	modId?: string;
	modIcon?: string | null;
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
		gamePath: undefined as string | undefined,
		newModId: undefined as string | undefined,
		newModVersion: undefined as string | undefined,
		newModAuthor: undefined as string | undefined,
		newModIcon: undefined as string | null | undefined,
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
	context?: ReplaceModContext,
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
					gamePath: context?.gamePath,
					newModId: context?.newModId,
					newModVersion: context?.newModVersion,
					newModAuthor: context?.newModAuthor,
					newModIcon: context?.newModIcon,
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
		gamePath: undefined,
		newModId: undefined,
		newModVersion: undefined,
		newModAuthor: undefined,
		newModIcon: undefined,
	};
	resolve?.(value);
};

export const unverifiedDialogStore = $state({
	value: {
		open: false,
		modName: "",
		signer: "",
		keyListOffline: false,
		fromRepository: false,
		gamePath: undefined as string | undefined,
		modId: undefined as string | undefined,
		modVersion: undefined as string | undefined,
		modAuthor: undefined as string | undefined,
		modIcon: undefined as string | null | undefined,
	},
});

let activeUnverifiedResolver: ((value: boolean) => void) | undefined = undefined;

export const confirmUnverifiedMod = (
	modName: string,
	signer: string,
	keyListOffline: boolean,
	fromRepository = false,
	context?: UnverifiedModContext,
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
					gamePath: context?.gamePath,
					modId: context?.modId,
					modVersion: context?.modVersion,
					modAuthor: context?.modAuthor,
					modIcon: context?.modIcon,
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
		gamePath: undefined,
		modId: undefined,
		modVersion: undefined,
		modAuthor: undefined,
		modIcon: undefined,
	};
	resolve?.(value);
};

export type DependenciesChoice = "install" | "skip" | "cancel";

export const dependenciesDialogStore = $state({
	value: {
		open: false,
		modName: "",
		items: [] as DependencyToInstall[],
		gamePath: undefined as string | undefined,
		modId: undefined as string | undefined,
		modIcon: undefined as string | null | undefined,
	},
});

let activeDependenciesResolver: ((value: DependenciesChoice) => void) | undefined = undefined;

// "install" fetches the listed mods first, "skip" installs the mod alone, "cancel" stops.
export const confirmDependencies = (
	modName: string,
	items: DependencyToInstall[],
	context?: DependenciesContext,
): Promise<DependenciesChoice> => {
	return nextDialog(
		() =>
			new Promise<DependenciesChoice>((resolve) => {
				dependenciesDialogStore.value = {
					open: true,
					modName,
					items,
					gamePath: context?.gamePath,
					modId: context?.modId,
					modIcon: context?.modIcon,
				};
				activeDependenciesResolver = resolve;
			}),
	);
};

export const resolveDependencies = (value: DependenciesChoice) => {
	const resolve = activeDependenciesResolver;
	activeDependenciesResolver = undefined;
	dependenciesDialogStore.value = {
		open: false,
		modName: "",
		items: [],
		gamePath: undefined,
		modId: undefined,
		modIcon: undefined,
	};
	resolve?.(value);
};

export type ServerModsQuestion = {
	serverName: string;
	steps: ServerModStep[];
	/** The server can be played from another instance, so this one keeps its mods. */
	separable: boolean;
	/** That instance, when there already is one. */
	otherName?: string;
	/** Instance game path for resolving installed mod icons. */
	gamePath?: string;
};

export type ServerModsChoice = {
	/** The changes to make, where the player may have chosen to delete a mod. */
	steps: ServerModStep[];
	separate: boolean;
};

const noServerMods: ServerModsQuestion & { open: boolean } = {
	open: false,
	serverName: "",
	steps: [],
	separable: false,
	gamePath: undefined,
};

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
	if (preparedInstances.value.length === 1) {
		return Promise.resolve(preparedInstances.value[0]);
	}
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
