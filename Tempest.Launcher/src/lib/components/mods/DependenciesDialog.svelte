<script lang="ts">
	import { DownloadIcon, PackagePlusIcon, PowerIcon } from "@hugeicons/core-free-icons";
	import Icon from "$lib/components/ui/Icon.svelte";
	import Modal from "$lib/components/ui/Modal.svelte";
	import { createModMetaLookup } from "$lib/mods/modIcons.svelte";
	import { m } from "$lib/paraglide/messages";
	import ModAvatar from "./ModAvatar.svelte";
	import type { DependencyToInstall } from "$lib/mods/dependencies";

	type Choice = "install" | "skip" | "cancel";

	interface Props {
		open: boolean;
		modName: string;
		items: DependencyToInstall[];
		gamePath?: string;
		modId?: string;
		modIcon?: string | null;
		onconfirm: (choice: Choice) => void;
		oncancel: () => void;
	}

	let {
		open = $bindable(false),
		modName,
		items,
		gamePath,
		modId,
		modIcon,
		onconfirm,
		oncancel,
	}: Props = $props();

	// Turned-off dependencies are switched back on rather than downloaded again.
	const enabling = $derived(items.filter((item) => item.enableName).length);
	const mix = $derived(
		enabling === 0 ? "install" : enabling === items.length ? "enable" : "both",
	);

	const lookup = createModMetaLookup(
		() => gamePath ?? "",
		() => [modId, ...items.map((item) => item.id)].filter((id): id is string => !!id),
		() => open,
	);

	function choose(choice: Choice) {
		onconfirm(choice);
		open = false;
	}

	function handleCancel() {
		oncancel();
		open = false;
	}
</script>

<Modal
	bind:open
	title={m.deps_dialog_title()}
	icon={PackagePlusIcon}
	description={m.deps_dialog_heading({ name: modName, count: items.length })}
	class="max-w-lg"
	onclose={handleCancel}
>
	<div class="space-y-4">
		<div class="flex items-center gap-3">
			{#if modId || modIcon}
				<ModAvatar src={lookup.iconOf(modId, modIcon)} size={36} tone="primary" />
			{/if}
			<p class="text-base-content/70 text-sm">
				{mix === "enable"
					? m.deps_dialog_enable_message({ count: items.length })
					: mix === "both"
						? m.deps_dialog_both_message()
						: m.deps_dialog_message()}
			</p>
		</div>

		<!-- Everything wraps rather than truncates: the dialog is the one place these names are read -->
		<ul class="flex flex-col gap-2">
			{#each items as item (item.id)}
				<li
					data-panel
					class="bg-base-200 border-base-300 rounded-box flex items-center gap-3 border px-3.5 py-2.5 text-sm"
				>
					<ModAvatar src={lookup.iconOf(item.id)} size={40} />
					<div class="min-w-0 flex-1">
						<p class="wrap-break-word">
							<span class="font-semibold">{item.name}</span>
							<span
								class="text-base-content/55 ml-1.5 font-mono text-xs whitespace-nowrap"
							>
								v{item.version}
							</span>
						</p>
						<p class="text-base-content/60 text-xs wrap-break-word">
							{m.deps_dialog_required_by({ names: item.requiredBy.join(", ") })}
						</p>
					</div>
					{#if item.enableName}
						<span class="badge badge-warning badge-soft badge-sm shrink-0 gap-1">
							<Icon icon={PowerIcon} size={12} />
							{m.deps_dialog_turned_off()}
						</span>
					{:else}
						<span class="badge badge-primary badge-soft badge-sm shrink-0 gap-1">
							<Icon icon={DownloadIcon} size={12} />
							{m.repo_install()}
						</span>
					{/if}
				</li>
			{/each}
		</ul>
	</div>

	{#snippet actions()}
		<button class="btn btn-ghost btn-sm" type="button" onclick={() => choose("skip")}>
			{mix === "enable" ? m.deps_dialog_keep_off() : m.deps_dialog_skip()}
		</button>
		<button class="btn btn-primary btn-sm" type="button" onclick={() => choose("install")}>
			{#if mix === "enable"}
				<Icon icon={PowerIcon} size={14} />
				{m.deps_dialog_enable()}
			{:else}
				<Icon icon={DownloadIcon} size={14} />
				{mix === "both" ? m.deps_dialog_enable_install() : m.deps_dialog_install()}
			{/if}
		</button>
	{/snippet}
</Modal>
