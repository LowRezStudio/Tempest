<script lang="ts">
	import { goto } from "$app/navigation";
	import {
		CopyIcon,
		EllipsisVerticalIcon,
		FolderOpenIcon,
		ShieldCheckIcon,
		TrashIcon,
	} from "@hugeicons/core-free-icons";
	import DeleteInstanceDialog from "$lib/components/library/DeleteInstanceDialog.svelte";
	import DuplicateInstanceDialog from "$lib/components/library/DuplicateInstanceDialog.svelte";
	import ContextMenu, { type ContextMenuItem } from "$lib/components/ui/ContextMenu.svelte";
	import Icon from "$lib/components/ui/Icon.svelte";
	import PopoverMenu from "$lib/components/ui/PopoverMenu.svelte";
	import PopoverMenuItem from "$lib/components/ui/PopoverMenuItem.svelte";
	import { deleteInstance } from "$lib/core/instance-delete";
	import { manifestIdOf, verifyFiles } from "$lib/core/instance-maintenance";
	import { isGameRunning } from "$lib/mods/installQueue.svelte";
	import { m } from "$lib/paraglide/messages";
	import { openPath } from "$lib/platform/api";
	import { instancesSharing } from "$lib/stores/instance.svelte";
	import { gameFolderOf } from "$lib/utils/gameFolder";
	import type { Instance } from "$lib/types/instance";
	import type { Snippet } from "svelte";

	interface Props {
		instance: Instance;
		triggerClass?: string;
		/** Leaves out what the instance page already has as buttons: its folder and Delete */
		compact?: boolean;
		/** Optional actions prepended to the right-click context menu above management items */
		leadingItems?: ContextMenuItem[];
		/** Opens the menu on a right-click of this element and optionally provides the popover trigger button */
		target?: Snippet<[Record<string, unknown>, Snippet]>;
	}

	let {
		instance,
		triggerClass = "btn btn-sm btn-square btn-ghost",
		compact = false,
		leadingItems,
		target,
	}: Props = $props();

	let open = $state(false);
	let showDuplicate = $state(false);
	let showDeleteConfirm = $state(false);

	let isReady = $derived(instance.state.type === "prepared");
	// Repairing and verifying write into the game folder, so neither while it is in use.
	let inUse = $derived(instancesSharing(instance.path).some((i) => isGameRunning(i.path)));
	let canRestore = $derived(!!(instance.path && manifestIdOf(instance)));

	async function openFolder() {
		if (!instance?.path) return;
		await openPath(gameFolderOf(instance.path));
	}

	async function handleDeleteConfirm(mode: "library" | "library_mods" | "delete") {
		if (!instance) return;
		await deleteInstance(instance, mode);
	}

	function handleRestore() {
		if (!isReady || inUse) return;
		if (verifyFiles(instance)) void goto("/downloads");
	}

	const managementItems = $derived.by((): ContextMenuItem[] => {
		const list: ContextMenuItem[] = [];
		if (!compact) {
			list.push({
				label: m.instancemenu_browse_folder(),
				icon: FolderOpenIcon,
				onselect: openFolder,
				disabled: !instance.path,
			});
		}
		if (isReady) {
			list.push({
				label: m.instancemenu_duplicate(),
				icon: CopyIcon,
				onselect: () => (showDuplicate = true),
			});
			if (canRestore) {
				list.push({
					label: m.instance_verify_title(),
					icon: ShieldCheckIcon,
					onselect: handleRestore,
					disabled: inUse,
				});
			}
		}
		if (!compact) {
			if (list.length > 0) list.push({ type: "separator" });
			list.push({
				label: m.instancemenu_delete_instance(),
				icon: TrashIcon,
				onselect: () => (showDeleteConfirm = true),
				danger: true,
			});
		}
		return list;
	});

	const contextItems = $derived.by((): ContextMenuItem[] => {
		const leading = leadingItems ?? [];
		if (leading.length === 0) return managementItems;
		return [...leading, { type: "separator" }, ...managementItems];
	});
</script>

{#snippet menuButton()}
	<PopoverMenu bind:open {triggerClass} triggerLabel={m.instancemenu_more()}>
		{#snippet trigger()}
			<Icon icon={EllipsisVerticalIcon} size={16} />
		{/snippet}
		{#snippet children()}
			{#each managementItems as item, index (item.type === "separator" ? `sep-${index}` : item.label)}
				{#if item.type === "separator"}
					<li
						role="separator"
						class="border-base-content/10 pointer-events-none my-1 border-t"
					></li>
				{:else}
					<PopoverMenuItem
						type="button"
						disabled={item.disabled}
						class={item.danger ? "text-error" : ""}
						onclick={() => {
							open = false;
							item.onselect();
						}}
					>
						{#if item.icon}
							<Icon icon={item.icon} size={16} />
						{/if}
						{item.label}
					</PopoverMenuItem>
				{/if}
			{/each}
		{/snippet}
	</PopoverMenu>
{/snippet}

{#if target}
	<ContextMenu items={contextItems} label={instance.label}>
		{#snippet children(menuProps)}
			{@render target(menuProps, menuButton)}
		{/snippet}
	</ContextMenu>
{:else}
	{@render menuButton()}
{/if}

<DuplicateInstanceDialog bind:open={showDuplicate} {instance} />
<DeleteInstanceDialog bind:open={showDeleteConfirm} {instance} onconfirm={handleDeleteConfirm} />
