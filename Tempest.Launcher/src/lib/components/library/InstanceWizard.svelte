<script lang="ts">
	import { goto } from "$app/navigation";
	import {
		CheckIcon,
		ChevronDownIcon,
		CloudDownloadIcon,
		CopyIcon,
		FolderOpenIcon,
		InfoIcon,
		PlusIcon,
		ServerIcon,
		TerminalIcon,
	} from "@hugeicons/core-free-icons";
	import Icon from "$lib/components/ui/Icon.svelte";
	import Modal from "$lib/components/ui/Modal.svelte";
	import versions from "$lib/data/versions.json";
	import { m } from "$lib/paraglide/messages";
	import { open as openDialog, join, platform } from "$lib/platform/api";
	import { RIGBY_BASE_URL, RIGBY_MANIFEST_URL_TEMPLATE } from "$lib/rigby/constants";
	import { restoreQueue } from "$lib/rigby/restore-queue";
	import {
		addInstance,
		freeLabel,
		instanceAt,
		preparedInstances,
	} from "$lib/stores/instance.svelte";
	import { DEFAULT_RIFT_SERVER_ID, loginServers } from "$lib/stores/login-servers.svelte";
	import { defaultInstancePath } from "$lib/stores/settings.svelte";
	import { instanceWizardPatch, instanceWizardTab } from "$lib/stores/ui.svelte";
	import { gameFolderOf } from "$lib/utils/gameFolder";
	import { downloadablePatches } from "$lib/utils/versions";
	import { authFor, FolderImport, newInstance, type LoginMethod } from "./folder-import.svelte";
	import FolderImportPanel from "./FolderImportPanel.svelte";
	import LoginMethodPicker from "./LoginMethodPicker.svelte";
	import PatchPicker from "./PatchPicker.svelte";

	interface Props {
		open?: boolean;
	}

	let { open = $bindable(false) }: Props = $props();

	type Mode = "download" | "folder";

	const modes = [
		{
			mode: "download",
			Icon: CloudDownloadIcon,
			title: m.library_download_patch,
			hint: m.library_download_patch_hint,
		},
		{
			mode: "folder",
			Icon: FolderOpenIcon,
			title: m.library_import_folder,
			hint: m.library_import_folder_hint,
		},
	] as const;

	let mode = $state<Mode>("download");
	let name = $state("");
	let downloadId = $state("");
	let installFolder = $state("");
	let installTarget = $state<{ path: string; copy: boolean } | null>(null);
	let loginMethod = $state<LoginMethod>();
	let downloadServerId = $state<string | undefined>(DEFAULT_RIFT_SERVER_ID);
	let copyStatus = $state<"idle" | "copied" | "failed">("idle");

	const importer = new FolderImport(
		() => open && mode === "folder",
		() => name,
	);

	const downloadPatch = $derived(versions.find((v) => v.id === downloadId));
	const patch = $derived(mode === "download" ? downloadPatch : importer.patch);
	const defaultName = $derived.by(() => {
		if (mode === "folder" && importer.single && importer.again) {
			return importer.label(importer.single, patch);
		}
		return patch ? freeLabel(patch.name) : m.wizard_name_placeholder();
	});

	const appId = $derived(patch?.appId ?? 444090);
	const isPts = $derived(
		(appId !== 444090 && appId !== 44090) || !!patch?.name?.toLowerCase().includes("pts"),
	);
	const depotId = $derived(isPts ? 596351 : 444091);

	const riftServer = $derived(
		loginServers.value.find((s) => s.id === DEFAULT_RIFT_SERVER_ID) ?? loginServers.value[0],
	);

	const showServerPicker = $derived(
		mode === "download"
			? downloadPatch?.version === "8.1"
			: importer.patch?.version === "8.1" && !importer.again && !importer.bulk,
	);
	const activeServerId = $derived(
		mode === "download" ? downloadServerId : importer.loginServerId,
	);
	function setActiveServerId(id: string | undefined) {
		if (mode === "download") downloadServerId = id;
		else importer.loginServerId = id;
	}

	// Only ask for Hi-Rez/Steam/Epic portal sign-in when Official is picked instead of Rift.
	const needsLogin = $derived(
		mode === "download" && downloadPatch?.version === "8.1" && !downloadServerId,
	);

	const ready = $derived(
		mode === "download" ? !!downloadPatch && (!needsLogin || !!loginMethod) : importer.ready,
	);

	const depotDownloaderCommand = $derived.by(() => {
		if (!downloadPatch) return "";
		const binary = platform() === "windows" ? ".\\DepotDownloader.exe" : "./DepotDownloader";
		const dir = installTarget?.path || "<install-path>";
		return `${binary} -app ${appId} -depot ${depotId} -manifest ${downloadPatch.id} -os windows -dir "${dir}" -qr -remember-password`;
	});

	// A patch already in the library gets another copy beside it: "8.1 (2)", then "8.1 (3)".
	async function resolveTarget(version: string) {
		const base = installFolder.trim() || defaultInstancePath.value;
		for (let n = 1; ; n++) {
			const folder = n === 1 ? version : `${version} (${n})`;
			const path = base ? await join(base, folder) : `/instances/${folder}`;
			if (!instanceAt(path)) return { path, copy: n > 1 };
		}
	}

	$effect(() => {
		const version = downloadPatch?.version;
		if (!version) {
			installTarget = null;
			return;
		}
		let stale = false;
		void resolveTarget(version).then((target) => {
			if (!stale) installTarget = target;
		});
		return () => {
			stale = true;
		};
	});

	const owned = $derived(
		downloadPatch && preparedInstances.value.find((i) => i.version === downloadPatch.version),
	);

	function useOwnedFiles() {
		if (!owned) return;
		importer.add([{ path: gameFolderOf(owned.path) }]);
		mode = "folder";
	}

	async function browseInstallFolder() {
		const path = await openDialog({
			directory: true,
			title: m.wizard_select_install_folder(),
			defaultPath: installFolder || defaultInstancePath.value || undefined,
		});
		if (path) installFolder = path;
	}

	async function handleCreate() {
		if (!ready) return;

		if (mode === "download") {
			const target = downloadPatch!;
			const { path } = await resolveTarget(target.version);
			addInstance(
				newInstance(
					{
						label: name.trim() || freeLabel(target.name || target.version),
						version: target.version,
						manifestId: target.id,
						appId,
						path,
						state: { type: "downloading" },
					},
					authFor(target.version, loginMethod),
					target.version === "8.1" ? downloadServerId : undefined,
				),
			);
			restoreQueue.add({
				manifests: [RIGBY_MANIFEST_URL_TEMPLATE.replace("{id}", target.id)],
				outDir: path,
				baseUrl: RIGBY_BASE_URL,
			});
			open = false;
			void goto("/downloads");
			return;
		}

		importer.import();
		open = false;
	}

	$effect(() => {
		if (open) {
			mode = instanceWizardTab.value;
			if (instanceWizardPatch.value) {
				const found = downloadablePatches.find(
					(p) => p.version === instanceWizardPatch.value,
				);
				if (found) downloadId = found.id;
			}
		} else {
			instanceWizardTab.value = "download";
			instanceWizardPatch.value = undefined;
			mode = "download";
			name = "";
			downloadId = "";
			installFolder = "";
			loginMethod = undefined;
			downloadServerId = DEFAULT_RIFT_SERVER_ID;
			importer.reset();
		}
	});

	async function handleCopyCommand() {
		if (!depotDownloaderCommand) return;
		try {
			await navigator.clipboard.writeText(depotDownloaderCommand);
			copyStatus = "copied";
		} catch (error) {
			console.error("Failed to copy command:", error);
			copyStatus = "failed";
		}
		setTimeout(() => {
			copyStatus = "idle";
		}, 2000);
	}
</script>

<Modal
	bind:open
	title={m.wizard_title()}
	icon={PlusIcon}
	description={m.wizard_description()}
	class="max-w-2xl"
	onsubmit={handleCreate}
>
	<div class="flex flex-col gap-5">
		<div role="radiogroup" aria-label={m.wizard_mode_label()} class="grid grid-cols-2 gap-2">
			{#each modes as o (o.mode)}
				{@const picked = mode === o.mode}
				<button
					type="button"
					role="radio"
					aria-checked={picked}
					class={[
						"rounded-field flex cursor-pointer items-start gap-2.5 border p-3 text-left transition-colors",
						picked
							? "border-primary bg-primary/10"
							: "border-base-300 bg-base-100 hover:border-primary/50",
					]}
					onclick={() => (mode = o.mode)}
				>
					<Icon
						icon={o.Icon}
						size={16}
						class={[
							"mt-0.5 shrink-0",
							picked ? "text-primary" : "text-base-content/50",
						]}
					/>
					<span class="min-w-0">
						<span class="block text-sm leading-tight font-medium">{o.title()}</span>
						<span class="text-base-content/60 mt-0.5 block text-xs leading-snug"
							>{o.hint()}</span
						>
					</span>
				</button>
			{/each}
		</div>

		{#if mode === "download"}
			<PatchPicker patches={downloadablePatches} bind:value={downloadId} />
		{:else}
			<FolderImportPanel {importer} />
		{/if}

		{#if showServerPicker}
			<div class="flex flex-col gap-1.5">
				<span class="text-base-content/60 text-xs">{m.instance_login_server_title()}</span>
				<div class="grid grid-cols-2 gap-2">
					{#if riftServer}
						<button
							type="button"
							class={[
								"rounded-field flex cursor-pointer items-center gap-2.5 border p-2.5 text-left transition-colors",
								activeServerId === riftServer.id
									? "border-primary bg-primary/10"
									: "border-base-300 bg-base-100 hover:border-primary/50",
							]}
							onclick={() => setActiveServerId(riftServer.id)}
						>
							{#if riftServer.rift?.iconUrl}
								<img
									src={riftServer.rift.iconUrl}
									alt=""
									class="size-6 shrink-0 rounded object-cover"
								/>
							{:else}
								<Icon icon={ServerIcon} size={18} class="text-primary shrink-0" />
							{/if}
							<span class="min-w-0">
								<span class="flex items-center gap-1.5 text-sm font-medium">
									{riftServer.name}
									<span class="badge badge-primary badge-xs"
										>{m.rift_default_server_badge()}</span
									>
								</span>
								<span class="text-base-content/60 block truncate text-xs"
									>{riftServer.rift?.description || riftServer.baseUrl}</span
								>
							</span>
						</button>
					{/if}
					<button
						type="button"
						class={[
							"rounded-field flex cursor-pointer items-center gap-2.5 border p-2.5 text-left transition-colors",
							!activeServerId
								? "border-primary bg-primary/10"
								: "border-base-300 bg-base-100 hover:border-primary/50",
						]}
						onclick={() => setActiveServerId(undefined)}
					>
						<Icon icon={ServerIcon} size={18} class="text-base-content/60 shrink-0" />
						<span class="min-w-0">
							<span class="block text-sm font-medium"
								>{m.instance_login_server_hirez()}</span
							>
							<span class="text-base-content/60 block truncate text-xs"
								>{m.instance_login_server_hirez_desc()}</span
							>
						</span>
					</button>
				</div>
			</div>
		{/if}

		{#if needsLogin}
			<LoginMethodPicker bind:value={loginMethod} />
		{/if}

		<div class={["grid gap-3", mode === "download" && "grid-cols-2"]}>
			<label class="flex flex-col gap-1">
				<span class="text-base-content/60 flex justify-between text-xs">
					<span>{m.wizard_instance_name()}</span>
					<span>{m.common_optional()}</span>
				</span>
				<input
					type="text"
					class="input input-sm w-full"
					placeholder={defaultName}
					bind:value={name}
				/>
			</label>
			{#if mode === "download"}
				<div class="flex flex-col gap-1">
					<label
						for="wizard-install-folder"
						class="text-base-content/60 flex justify-between text-xs"
					>
						<span>{m.wizard_installation_path()}</span>
						<span>{m.common_optional()}</span>
					</label>
					<div class="join w-full">
						<input
							id="wizard-install-folder"
							type="text"
							class="input input-sm join-item min-w-0 flex-1 font-mono"
							spellcheck="false"
							placeholder={defaultInstancePath.value || undefined}
							bind:value={installFolder}
						/>
						<button
							type="button"
							class="btn btn-sm btn-square join-item"
							aria-label={m.common_browse()}
							title={m.common_browse()}
							onclick={browseInstallFolder}
						>
							<Icon icon={FolderOpenIcon} size={14} />
						</button>
					</div>
				</div>
				{#if installTarget}
					<p class="text-base-content/60 col-span-2 -mt-1 text-xs wrap-break-word">
						{installTarget.copy
							? m.wizard_installs_copy_to({ path: installTarget.path })
							: m.wizard_installs_to({ path: installTarget.path })}
						{#if owned}
							·
							<button type="button" class="link" onclick={useOwnedFiles}>
								{m.wizard_use_same_files({ name: owned.label })}
							</button>
						{/if}
					</p>
				{/if}
			{/if}
		</div>

		{#if mode === "download" && downloadPatch}
			<details class="group bg-base-100 border-base-300 rounded-field border">
				<summary
					class="text-base-content/70 hover:text-base-content flex cursor-pointer list-none items-center gap-2 px-3 py-2 text-sm [&::-webkit-details-marker]:hidden"
				>
					<Icon icon={TerminalIcon} size={14} />
					{m.wizard_depot_downloader_command()}
					<Icon
						icon={ChevronDownIcon}
						size={14}
						class="ml-auto opacity-60 transition-transform group-open:rotate-180"
					/>
				</summary>
				<div class="border-base-300 flex flex-col gap-2 border-t p-3">
					<p class="text-base-content/60 text-xs">{m.wizard_depot_downloader_hint()}</p>
					<div class="bg-base-200 rounded-field relative">
						<pre
							class="overflow-x-auto py-2 pr-20 pl-3 font-mono text-xs wrap-break-word whitespace-pre-wrap select-text">{depotDownloaderCommand}</pre>
						<button
							type="button"
							class="btn btn-ghost btn-xs absolute top-1.5 right-1.5"
							onclick={handleCopyCommand}
						>
							{#if copyStatus === "copied"}
								<Icon icon={CheckIcon} size={12} />
								{m.common_copied()}
							{:else}
								<Icon icon={CopyIcon} size={12} />
								{copyStatus === "failed" ? m.common_copy_failed() : m.common_copy()}
							{/if}
						</button>
					</div>
				</div>
			</details>
		{/if}
	</div>

	{#snippet actions()}
		<p
			class="text-base-content/55 mr-auto flex min-w-0 items-center gap-1.5 self-center text-xs"
		>
			<Icon icon={InfoIcon} size={12} class="shrink-0" />
			{mode === "download" ? m.wizard_download_footer() : m.wizard_import_footer()}
		</p>
		<button class="btn btn-ghost btn-sm" type="button" onclick={() => (open = false)}>
			{m.common_cancel()}
		</button>
		<button class="btn btn-primary btn-sm" type="submit" disabled={!ready}>
			{#if mode === "download"}
				<Icon icon={CloudDownloadIcon} size={14} />
				{m.wizard_download_and_create()}
			{:else if importer.detecting}
				<span class="loading loading-spinner loading-xs"></span>
				{m.common_identifying()}
			{:else}
				<Icon icon={FolderOpenIcon} size={14} />
				{importer.bulk
					? m.wizard_import_count({ count: importer.chosen.length })
					: m.wizard_import_instance()}
			{/if}
		</button>
	{/snippet}
</Modal>
