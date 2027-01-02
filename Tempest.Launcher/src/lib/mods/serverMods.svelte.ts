import { goto } from "$app/navigation";
import { page } from "$app/state";
import { duplicateInstance } from "$lib/core/instance-duplicate";
import { disableMod, listMods, removeMod } from "$lib/core/mods";
import { enableModAsking, ModChangeCancelledError } from "$lib/mods/enable";
import { isGameRunning } from "$lib/mods/installQueue.svelte";
import { installFromRepo } from "$lib/mods/repoInstall";
import { confirmServerMods } from "$lib/mods/ui.svelte";
import { m } from "$lib/paraglide/messages";
import { invoke } from "$lib/platform/api";
import { getQueryClient } from "$lib/queries/client";
import { fetchRepoVersions } from "$lib/queries/repo";
import {
	freeLabel,
	instanceMap,
	instancesSharing,
	updateInstance,
} from "$lib/stores/instance.svelte";
import { persistedJSON } from "$lib/stores/persisted.svelte";
import { addToast } from "$lib/stores/ui.svelte";
import { isServerCopy, planServerMods } from "$lib/utils/serverMods";
import type { EnabledMod, RiftModsRefusal, ServerMod } from "$ipc/contract";
import type { ModRecord } from "$lib/core/mods";
import type { Instance } from "$lib/types/instance";
import type { LoginServer } from "$lib/types/login-server";
import type { Dependency } from "$lib/utils/deps";
import type { ServerModStep } from "$lib/utils/serverMods";

// The ids each login server asked for when it was last joined, so updates leave them alone.
const serverModIds = persistedJSON<Record<string, string[]>>("tempest_server_mod_ids", {});

// The login server selected for the instance decides the version of this mod.
export function isServerMod(gamePath: string, modId: string): boolean {
	const instance = Object.values(instanceMap.value).find((item) => item?.path === gamePath);
	const serverId = instance?.launchOptions?.loginServerId;
	return !!serverId && !!serverModIds.value[serverId]?.includes(modId.toLowerCase());
}

export type ServerModsOutcome =
	| { ready: false }
	/** `mods` is what to tell the server; absent when it does not support mods. */
	| { ready: true; mods?: EnabledMod[] };

const enabledMods = (installed: ModRecord[]): EnabledMod[] =>
	installed
		.filter((mod) => mod.Enabled)
		.map((mod) => ({
			id: mod.Id,
			version: mod.Version,
			...(mod.PackageHash ? { sha256: mod.PackageHash } : {}),
		}));

async function plan(required: ServerMod[], installed: ModRecord[]): Promise<ServerModStep[]> {
	const incompatible = new Map<string, Dependency[]>();
	await Promise.all(
		required.map(async (mod) => {
			const have = installed.find((item) => item.Id.toLowerCase() === mod.id);
			if (have && isServerCopy(have, mod)) return;
			// Without an answer, the CLI still reports the conflict when the mod installs.
			const versions = await fetchRepoVersions(mod.id).catch(() => []);
			const version = versions.find((item) => item.version === mod.version);
			if (version?.incompatible) incompatible.set(mod.id, version.incompatible);
		}),
	);
	return planServerMods(required, installed, incompatible);
}

async function applyStep(gamePath: string, step: ServerModStep): Promise<boolean> {
	if (step.action === "install" || step.action === "update") {
		const outcome = await installFromRepo(gamePath, step.id, step.version, step.name, {
			replace: step.action === "update",
			sha256: step.sha256,
			dependencies: "auto",
		});
		return outcome.status === "installed";
	}
	try {
		const change = { enable: enableModAsking, disable: disableMod, remove: removeMod }[
			step.action
		];
		const result = await change(gamePath, step.name);
		if (!result.Success) {
			addToast({ title: step.name, message: result.Message, tone: "error" });
		}
		return result.Success;
	} catch (error) {
		if (error instanceof ModChangeCancelledError) return false;
		throw error;
	} finally {
		void getQueryClient()?.invalidateQueries({ queryKey: ["mods", gamePath] });
	}
}

async function applySteps(gamePath: string, steps: ServerModStep[]): Promise<boolean> {
	for (const step of steps) {
		if (!(await applyStep(gamePath, step))) return false;
	}
	return true;
}

/** Starts another instance in place of the one being launched. */
export type PlayInstead = (other: Instance) => Promise<void>;

// Asks once for all the changes, then makes them; false when the launch cannot go on, also because
// the server is played from another instance instead.
async function changeMods(
	instance: Instance,
	server: LoginServer,
	installed: ModRecord[],
	steps: ServerModStep[],
	playInstead: PlayInstead,
): Promise<boolean> {
	if (isGameRunning(instance.path)) {
		addToast({
			title: m.server_mods_title({ name: server.name }),
			message: m.server_mods_game_running(),
			tone: "warning",
		});
		return false;
	}
	const other = instancesSharing(instance.path).find(
		(i) => i.id !== instance.id && i.launchOptions.loginServerId === server.id,
	);
	const chosen = await confirmServerMods({
		serverName: server.name,
		steps,
		separable:
			steps.some((step) => step.action === "disable" || step.action === "update") &&
			(!!other || installed.every((mod) => mod.Loader === "V3")),
		otherName: other?.label,
		gamePath: instance.path,
	});
	if (!chosen) return false;
	if (!chosen.separate) return applySteps(instance.path, chosen.steps);

	const target =
		other ??
		(await duplicateInstance(instance, freeLabel(`${instance.label} (${server.name})`)));
	updateInstance(instance.id, {
		launchOptions: { ...instance.launchOptions, loginServerId: undefined },
	});
	if (page.url.pathname === `/instance/${instance.id}`) void goto(`/instance/${target.id}`);
	// An instance that was already there asks for its own changes when it starts.
	if (other || (await applySteps(target.path, chosen.steps))) await playInstead(target);
	return false;
}

/**
 * Compares the instance's mods with what the login server requires, and offers to install, update
 * or switch the ones that differ.
 * @param instance - The instance about to launch.
 * @param server - Its login server.
 * @param playInstead - Called when the player leaves its mods alone and plays from another one.
 * @returns Whether the launch can go on, and the mods to report to the server.
 */
export async function prepareServerMods(
	instance: Instance,
	server: LoginServer,
	playInstead: PlayInstead,
): Promise<ServerModsOutcome> {
	let required: ServerMod[] | null;
	try {
		required = await invoke("rift-mods:required", { serverUrl: server.baseUrl });
	} catch (error) {
		// The server decides again when it is asked for a ticket.
		console.warn(`could not read the mods ${server.name} requires`, error);
		return { ready: true };
	}
	const { [server.id]: _, ...others } = serverModIds.value;
	serverModIds.value = required?.length
		? { ...others, [server.id]: required.map((mod) => mod.id) }
		: others;
	if (!required) return { ready: true };

	let installed = await listMods(instance.path);
	const steps = await plan(required, installed);
	if (steps.length > 0) {
		if (!(await changeMods(instance, server, installed, steps, playInstead))) {
			return { ready: false };
		}
		installed = await listMods(instance.path);
		const left = await plan(required, installed);
		if (left.length > 0) {
			addToast({
				title: m.server_mods_title({ name: server.name }),
				message: m.server_mods_failed({ names: left.map((step) => step.name).join(", ") }),
				tone: "error",
			});
			return { ready: false };
		}
	}
	return { ready: true, mods: enabledMods(installed) };
}

/**
 * Handles a ticket refused because of the player's mods: offers to turn off or delete the ones the
 * server does not allow.
 * @param instance - The instance about to launch.
 * @param server - The login server that refused.
 * @param refusal - Its answer.
 * @param playInstead - Called when the player leaves its mods alone and plays from another one.
 * @returns Whether asking for a ticket again makes sense.
 */
export async function settleModsRefusal(
	instance: Instance,
	server: LoginServer,
	refusal: RiftModsRefusal,
	playInstead: PlayInstead,
): Promise<boolean> {
	const ids = new Set(refusal.ids.map((id) => id.toLowerCase()));
	const installed = refusal.kind === "not-allowed" ? await listMods(instance.path) : [];
	const steps = installed
		.filter((mod) => mod.Enabled && ids.has(mod.Id.toLowerCase()))
		.map((mod): ServerModStep => ({
			action: "disable",
			id: mod.Id,
			name: mod.Name,
			version: mod.Version,
		}));
	if (steps.length > 0) return changeMods(instance, server, installed, steps, playInstead);
	addToast({
		title: m.server_mods_title({ name: server.name }),
		message: refusal.message,
		tone: "error",
		duration: 0,
	});
	return false;
}
