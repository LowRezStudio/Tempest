<script lang="ts" module>
	// A right-click on another instance does not count as leaving the open menu, so the next
	// one to open closes it.
	let closeOpenMenu: (() => void) | undefined;
</script>

<script lang="ts">
	import { goto } from "$app/navigation";
	import {
		Copy,
		EllipsisVertical,
		FolderOpen,
		RefreshCw,
		ShieldCheck,
		Trash,
	} from "@lucide/svelte";
	import { ContextMenu } from "bits-ui";
	import DeleteInstanceDialog from "$lib/components/library/DeleteInstanceDialog.svelte";
	import DuplicateInstanceDialog from "$lib/components/library/DuplicateInstanceDialog.svelte";
	import PopoverMenu from "$lib/components/ui/PopoverMenu.svelte";
	import PopoverMenuItem from "$lib/components/ui/PopoverMenuItem.svelte";
	import { deleteInstance } from "$lib/core/instance-delete";
	import { manifestIdOf, runSetup, verifyFiles } from "$lib/core/instance-maintenance";
	import { isGameRunning } from "$lib/mods/installQueue.svelte";
	import { m } from "$lib/paraglide/messages";
	import { openPath } from "$lib/platform/api";
	import { instancesSharing } from "$lib/stores/instance.svelte";
	import { gameFolderOf } from "$lib/utils/gameFolder";
	import { keepsFocus } from "./QuickSettingMenu.svelte";
	import type { Instance } from "$lib/types/instance";
	import type { Snippet } from "svelte";

	interface Props {
		instance: Instance;
		triggerClass?: string;
		/** Leaves out what the instance page already has as buttons: its folder and Delete */
		compact?: boolean;
		/** Opens the menu on a right-click of this element instead of from its own button */
		target?: Snippet<[Record<string, unknown>]>;
	}

	type MenuItem = {
		label: string;
		icon: typeof Trash;
		onselect: () => void;
		disabled?: boolean;
		danger?: boolean;
	};

	let {
		instance,
		triggerClass = "btn btn-sm btn-square btn-ghost",
		compact = false,
		target,
	}: Props = $props();

	let open = $state(false);
	let targetOpen = $state(false);

	function setTargetOpen(value: boolean) {
		if (value && !targetOpen) {
			closeOpenMenu?.();
			closeOpenMenu = () => (targetOpen = false);
		}
		targetOpen = value;
	}
	// Whether the right-click menu closed on a choice: what that opened keeps the focus then.
	let chosen = false;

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

	function handleRunSetup() {
		if (!isReady || inUse) return;
		void runSetup(instance);
	}

	function handleRestore() {
		if (!isReady || inUse) return;
		if (verifyFiles(instance)) void goto("/downloads");
	}

	const items = $derived.by(() => {
		const list: MenuItem[] = [];
		if (!compact && !target) {
			list.push({
				label: m.instancemenu_browse_folder(),
				icon: FolderOpen,
				onselect: openFolder,
				disabled: !instance.path,
			});
		}
		if (isReady) {
			list.push(
				{
					label: m.instancemenu_duplicate(),
					icon: Copy,
					onselect: () => (showDuplicate = true),
				},
				{
					label: m.instance_setup_title(),
					icon: RefreshCw,
					onselect: handleRunSetup,
					disabled: inUse,
				},
			);
			if (canRestore) {
				list.push({
					label: m.instance_verify_title(),
					icon: ShieldCheck,
					onselect: handleRestore,
					disabled: inUse,
				});
			}
		}
		if (!compact) {
			list.push({
				label: m.instancemenu_delete_instance(),
				icon: Trash,
				onselect: () => (showDeleteConfirm = true),
				danger: true,
			});
		}
		return list;
	});
</script>

{#if target}
	<ContextMenu.Root bind:open={() => targetOpen, setTargetOpen}>
		<ContextMenu.Trigger>
			{#snippet child({ props })}
				{@render target(props)}
			{/snippet}
		</ContextMenu.Trigger>
		<ContextMenu.Portal>
			<ContextMenu.Content
				preventScroll={false}
				data-popover-menu
				aria-label={instance.label}
				onCloseAutoFocus={(event) => {
					if (chosen) event.preventDefault();
					chosen = false;
					keepsFocus(event);
				}}
				class="bg-base-300 rounded-box border-base-content/10 popover-animate z-50 min-w-[180px] border p-1 shadow-xl outline-none"
			>
				<ul role="none" class="menu w-52">
					{#each items as item (item.label)}
						<ContextMenu.Item
							disabled={item.disabled}
							onSelect={() => {
								chosen = true;
								item.onselect();
							}}
						>
							{#snippet child({ props })}
								<li role="none">
									<button
										{...props}
										type="button"
										disabled={item.disabled}
										class={[
											"data-highlighted:bg-base-content/10 cursor-pointer",
											item.danger && "text-error",
										]}
									>
										<item.icon size={16} />
										{item.label}
									</button>
								</li>
							{/snippet}
						</ContextMenu.Item>
					{/each}
				</ul>
			</ContextMenu.Content>
		</ContextMenu.Portal>
	</ContextMenu.Root>
{:else}
	<PopoverMenu bind:open {triggerClass} triggerLabel={m.instancemenu_more()}>
		{#snippet trigger()}
			<EllipsisVertical size={16} />
		{/snippet}
		{#snippet children()}
			{#each items as item (item.label)}
				<PopoverMenuItem
					type="button"
					disabled={item.disabled}
					class={item.danger ? "text-error" : ""}
					onclick={() => {
						open = false;
						item.onselect();
					}}
				>
					<item.icon size={16} />
					{item.label}
				</PopoverMenuItem>
			{/each}
		{/snippet}
	</PopoverMenu>
{/if}

<DuplicateInstanceDialog bind:open={showDuplicate} {instance} />
<DeleteInstanceDialog bind:open={showDeleteConfirm} {instance} onconfirm={handleDeleteConfirm} />
