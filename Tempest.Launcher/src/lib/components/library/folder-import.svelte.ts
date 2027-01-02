import { useQueryClient } from "@tanstack/svelte-query";
import { untrack } from "svelte";
import { unmarkInstancePathDismissed } from "$lib/core/auto-import.svelte";
import { addDuplicate, duplicateInstance, listDuplicates } from "$lib/core/instance-duplicate";
import { describeError, listMods, type ModRecord } from "$lib/core/mods";
import versions from "$lib/data/versions.json";
import { m } from "$lib/paraglide/messages";
import { invoke } from "$lib/platform/api";
import { buildQueryOptions } from "$lib/queries/core";
import { createFoundInstallationsQuery } from "$lib/queries/instance";
import { folderName } from "$lib/rigby/format";
import { addInstance, freeLabel, instanceMap } from "$lib/stores/instance.svelte";
import { DEFAULT_RIFT_SERVER_ID } from "$lib/stores/login-servers.svelte";
import { defaultInstancePath } from "$lib/stores/settings.svelte";
import { addToast } from "$lib/stores/ui.svelte";
import { normalizePath } from "$lib/utils/gameFolder";
import type { CanonicalPathEntry } from "$ipc/contract";
import type { InstallationSource } from "$lib/platforms/discovery";
import type { Instance, InstanceAuth, AuthProvider } from "$lib/types/instance";
import type { Patch } from "$lib/utils/versions";

export type LoginMethod = AuthProvider;

type Detection = {
	versionId: string;
	/** The folder can't be imported (not a game install, a build of no known patch, or the CLI failed). */
	error: string;
};

export type Folder = Detection & {
	/** The normalized path, so one folder spelled two ways is listed once */
	key: string;
	path: string;
	/** Where the scan found it; unset for folders added by hand */
	source?: InstallationSource;
	/** Added by hand, whether the scan finds it too or not */
	byHand: boolean;
	selected: boolean;
	loading: boolean;
	mods: ModRecord[];
	modsLoading: boolean;
};

export function findExistingInstance(targetPath: string) {
	const target = normalizePath(targetPath);
	return Object.values(instanceMap.value).find(
		(i) => !!i?.path && normalizePath(i.path) === target,
	);
}

export function loginOf(source: InstallationSource | undefined): LoginMethod | undefined {
	return source === "steam" || source === "epic" ? source : undefined;
}

/**
 * The sign-in a new instance remembers: 8.1 needs a portal, older builds prompt themselves.
 * @param version - The instance's game version.
 * @param method - The picked sign-in, if any.
 * @returns The auth to store, or undefined for the client's own Hi-Rez login.
 */
export function authFor(
	version: string | undefined,
	method: LoginMethod | undefined,
): InstanceAuth | undefined {
	if (version !== "8.1" || !method) return undefined;
	return { provider: method };
}

export function newInstance(
	fields: Pick<Instance, "label" | "version" | "manifestId" | "appId" | "path" | "state">,
	auth?: InstanceAuth,
	loginServerId?: string,
): Instance {
	return {
		id: crypto.randomUUID(),
		...fields,
		launchOptions: {
			dllList: [],
			args:
				fields.version && fields.version !== "8.1"
					? ["Shootingrange_P?game=ShootingRange"]
					: [],
			noDefaultArgs: false,
			log: false,
			auth,
			...(loginServerId ? { loginServerId } : {}),
		},
	};
}

/**
 * Importing game folders as instances: what the scan found and folders added by hand, each
 * identified, ticked ones imported. Create it while a component initializes.
 */
export class FolderImport {
	folders = $state<Folder[]>([]);
	loginMethod = $state<LoginMethod>();
	loginServerId = $state<string | undefined>(DEFAULT_RIFT_SERVER_ID);

	readonly found: ReturnType<typeof createFoundInstallationsQuery>;

	/** Ticked folders that can become instances */
	chosen = $derived(this.folders.filter((f) => f.selected && !f.error));
	single = $derived(this.chosen.length === 1 ? this.chosen[0] : undefined);
	bulk = $derived(this.chosen.length > 1);
	detecting = $derived(this.chosen.some((f) => f.loading));
	patch = $derived(this.single ? this.patchOf(this.single) : undefined);
	// Another instance of a folder in the library takes over the settings of the first.
	again = $derived(!!this.single && !!findExistingInstance(this.single.path));
	needsLogin = $derived(this.patch?.version === "8.1" && !this.again && !this.loginServerId);
	ready = $derived(
		this.chosen.length > 0 &&
			!this.detecting &&
			(this.bulk || this.again || (!!this.patch && (!this.needsLogin || !!this.loginMethod))),
	);
	// Folders added by hand come first and those already in the library last, else in the order
	// they came in.
	listed = $derived.by(() => {
		const rank = (f: Folder) => (f.byHand ? 0 : findExistingInstance(f.path) ? 2 : 1);
		return [...this.folders].sort((a, b) => rank(a) - rank(b));
	});

	readonly #name: () => string;
	readonly #queryClient = useQueryClient();

	/**
	 * @param active - Whether to scan and list what it finds.
	 * @param name - The name the user gave the new instances, if any.
	 */
	constructor(active: () => boolean, name: () => string = () => "") {
		this.#name = name;
		this.found = createFoundInstallationsQuery(
			() => (defaultInstancePath.value ? [defaultInstancePath.value] : []),
			active,
			() =>
				Object.values(instanceMap.value)
					.map((i) => i?.path)
					.filter((p): p is string => !!p),
		);

		// Scan results join the list while it is shown; they wait unticked.
		$effect(() => {
			const found = this.found.data;
			if (!active() || !found) return;
			untrack(() => this.add(found, false));
		});

		// An 8.1 copy found through Steam or Epic signs in there.
		$effect(() => {
			const suggested = this.needsLogin ? loginOf(this.single?.source) : undefined;
			if (suggested) this.loginMethod = suggested;
		});
	}

	patchOf(folder: Folder): Patch | undefined {
		return versions.find((v) => v.id === folder.versionId);
	}

	label(folder: Folder, found: Patch | undefined, several = this.bulk) {
		const name = this.#name().trim();
		const dir = folderName(folder.path);
		const known = findExistingInstance(folder.path)?.label ?? found?.name;
		if (several) {
			return name ? `${name} - ${dir}` : freeLabel(known ?? dir);
		}
		return name || freeLabel(known ?? m.wizard_paladins_instance());
	}

	/**
	 * Lists folders and identifies the new ones; one already listed is only ticked.
	 * @param entries - The folders, with where the scan found them.
	 * @param byHand - Whether they were added by hand; those start ticked, scan results don't.
	 */
	add(entries: { path: string; source?: InstallationSource }[], byHand = true) {
		const added: Folder[] = [];
		for (const { path, source } of entries) {
			const key = normalizePath(path);
			const listed =
				this.folders.find((f) => f.key === key) ?? added.find((f) => f.key === key);
			if (listed) {
				if (byHand) Object.assign(listed, { byHand, selected: true });
				continue;
			}
			// A folder already in the library goes by the patch it was set up with.
			const instance = findExistingInstance(path);
			added.push({
				key,
				path,
				source,
				byHand,
				selected: byHand,
				versionId: instance
					? (instance.manifestId ??
						versions.find((v) => v.version === instance.version)?.id ??
						"")
					: "",
				error: "",
				loading: !instance,
				mods: [],
				modsLoading: !instance,
			});
		}
		if (added.length === 0) return;
		this.folders = [...this.folders, ...added];
		void this.#detectFolders(added.filter((f) => f.loading).map((f) => f.key));
	}

	remove(key: string) {
		this.folders = this.folders.filter((f) => f.key !== key);
	}

	/** Adds the ticked folders to the library and sets each up. */
	import() {
		const picks = [...this.chosen];
		const several = picks.length > 1;
		for (const folder of picks) folder.selected = false;
		void this.#importAsync(picks, several);
	}

	async #importAsync(picks: Folder[], several: boolean) {
		const allPaths = [
			...picks.map((f) => f.path),
			...Object.values(instanceMap.value)
				.map((i) => i?.path)
				.filter((p): p is string => !!p),
		];
		const canonicalMap: Record<string, CanonicalPathEntry> =
			allPaths.length > 0
				? await invoke("platforms:canonicalize", { paths: allPaths }).catch(() => ({}))
				: {};

		const existingByKey = new Map<string, Instance>();
		for (const inst of Object.values(instanceMap.value)) {
			if (!inst?.path) continue;
			const key = canonicalMap[inst.path]?.key ?? normalizePath(inst.path);
			existingByKey.set(key, inst);
		}

		for (const folder of picks) {
			const found = this.patchOf(folder);
			const canonicalEntry = canonicalMap[folder.path];
			const targetPath = canonicalEntry?.canonical ?? folder.path;
			const targetKey = canonicalEntry?.key ?? normalizePath(folder.path);
			const existing = existingByKey.get(targetKey) ?? findExistingInstance(targetPath);

			await unmarkInstancePathDismissed(targetPath);

			if (existing) {
				const label = this.label(folder, found, several);
				duplicateInstance(existing, label, { copyMods: false }).catch((error: unknown) =>
					addToast({
						title: m.instance_duplicate_failed({ name: existing.label }),
						message: describeError(error),
						tone: "error",
						duration: 0,
					}),
				);
				continue;
			}
			// With several at once there is no sign-in question; each goes by where it was found.
			const method = several ? loginOf(folder.source) : this.loginMethod;
			const serverId =
				found?.version === "8.1"
					? several
						? DEFAULT_RIFT_SERVER_ID
						: this.loginServerId
					: undefined;
			const instance = newInstance(
				{
					label: this.label(folder, found, several),
					version: found?.version,
					manifestId: found?.id,
					appId: found?.appId ?? 444090,
					path: targetPath,
					state: { type: "prepared" },
				},
				authFor(found?.version, method),
				serverId,
			);
			existingByKey.set(targetKey, instance);
			addInstance(instance);
			void this.#discoverDuplicates(instance);
		}
	}

	reset() {
		this.folders = [];
		this.loginMethod = undefined;
		this.loginServerId = DEFAULT_RIFT_SERVER_ID;
	}

	async #discoverDuplicates(instance: Instance) {
		// Resetting the launcher leaves the folder's other instances on disk; bring them back too.
		for (const path of await listDuplicates(instance.path)) {
			if (findExistingInstance(path)) continue;
			addDuplicate(
				instanceMap.value[instance.id] ?? instance,
				freeLabel(instance.label),
				path,
			);
		}
	}

	async #detect(path: string): Promise<Detection> {
		try {
			const info = await this.#queryClient.fetchQuery(buildQueryOptions(path));
			if (!info) return { versionId: "", error: m.wizard_could_not_identify() };
			// Only a build Tempest knows exactly: verifying against a guessed patch would
			// overwrite the folder with that patch's files.
			const exact = versions.find((v) => v.id === info.Id);
			if (exact) return { versionId: exact.id, error: "" };
			return {
				versionId: "",
				error: info.Id
					? m.wizard_build_not_in_database({
							patchName: info.PatchName,
							versionGroup: info.VersionGroup,
						})
					: m.wizard_unknown_build(),
			};
		} catch (error) {
			console.error("Detection error:", error);
			return { versionId: "", error: m.wizard_identify_error() };
		}
	}

	// By key: a folder removed meanwhile is simply not updated.
	#updateFolder(key: string, fields: Partial<Folder>) {
		const folder = this.folders.find((f) => f.key === key);
		if (folder) Object.assign(folder, fields);
	}

	async #detectFolders(keys: string[]) {
		for (const key of keys) {
			const path = this.folders.find((f) => f.key === key)?.path;
			if (!path) continue;
			const detection = await this.#detect(path);
			this.#updateFolder(key, { ...detection, loading: false });
			const mods = detection.error ? [] : await listMods(path).catch(() => []);
			this.#updateFolder(key, { mods, modsLoading: false });
		}
	}
}
