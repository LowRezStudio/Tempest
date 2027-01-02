<script lang="ts">
	import { page } from "$app/state";
	import {
		CompassIcon,
		DownloadIcon,
		Home03Icon,
		NewspaperIcon,
		PackageIcon,
		PlusSignIcon,
		ScrollTextIcon,
		SettingsIcon,
	} from "@hugeicons/core-free-icons";
	import { flip } from "svelte/animate";
	import InstanceMenu from "$lib/components/library/InstanceMenu.svelte";
	import Icon, { type IconData } from "$lib/components/ui/Icon.svelte";
	import { m } from "$lib/paraglide/messages";
	import { instanceMap, preparedInstances } from "$lib/stores/instance.svelte";
	import {
		applySidebarInstanceOrder,
		moveSidebarTab,
		setSidebarInstanceOrder,
		sidebarLayout,
		sidebarZones,
	} from "$lib/stores/sidebar.svelte";
	import { instanceWizardOpen } from "$lib/stores/ui.svelte";
	import { createReorderable } from "$lib/utils/reorder.svelte";
	import SidebarInstanceItem from "./SidebarInstanceItem.svelte";
	import SidebarItem from "./SidebarItem.svelte";
	import { createTabDrag } from "./tabDrag.svelte";
	import type { SidebarTab, SidebarZone } from "$lib/stores/sidebar.svelte";
	import type { Instance } from "$lib/types/instance";

	const { macTrafficLightInset = false }: { macTrafficLightInset?: boolean } = $props();

	const tabs: Record<
		SidebarTab,
		{ href: string; label: () => string; icon: IconData; shown?: () => boolean }
	> = {
		onboarding: {
			href: "/onboarding",
			label: () => m.sidebar_get_started(),
			icon: CompassIcon,
			shown: () => Object.keys(instanceMap.value).length === 0,
		},
		home: { href: "/", label: () => m.sidebar_home(), icon: Home03Icon },
		browse: { href: "/browse", label: () => m.nav_browse(), icon: PackageIcon },
		downloads: { href: "/downloads", label: () => m.sidebar_downloads(), icon: DownloadIcon },
		news: { href: "/news", label: () => m.nav_news(), icon: NewspaperIcon },
		logs: { href: "/logs", label: () => m.sidebar_logs(), icon: ScrollTextIcon },
		settings: { href: "/settings", label: () => m.sidebar_settings(), icon: SettingsIcon },
	};
	const isShown = (tab: SidebarTab) => tabs[tab].shown?.() ?? true;

	let asideEl: HTMLElement | undefined = $state();
	const tabDrag = createTabDrag({
		container: () => asideEl,
		onDrop: (id, { zone, index }) => moveSidebarTab(id, zone, index, isShown),
	});

	// While a tab is dragged it already sits where it would land.
	const zoneTabs = $derived.by(() => {
		const layout = sidebarLayout.value;
		const { drag, target } = tabDrag;
		return Object.fromEntries(
			sidebarZones.map((zone) => {
				const shown = layout[zone].filter(isShown);
				if (!drag) return [zone, shown];
				const rest = shown.filter((tab) => tab !== drag.id);
				if (target?.zone === zone) rest.splice(target.index, 0, drag.id);
				return [zone, rest];
			}),
		) as Record<SidebarZone, SidebarTab[]>;
	});

	const orderedPrepared = $derived(applySidebarInstanceOrder(preparedInstances.value));

	let listEl: HTMLDivElement | undefined = $state();
	const reorder = createReorderable<Instance>({
		ids: () => orderedPrepared.map((i) => i.id),
		container: () => listEl,
		onReorder: setSidebarInstanceOrder,
	});
</script>

{#snippet zone(name: SidebarZone, spacing = "")}
	<div
		data-zone={name}
		class={["flex flex-col items-center gap-2", zoneTabs[name].length > 0 && spacing]}
	>
		{#each zoneTabs[name] as id (id)}
			{@const tab = tabs[id]}
			<div
				data-tab={id}
				class="tab-slot"
				class:is-ghost={tabDrag.drag?.id === id}
				animate:flip={{ duration: 150 }}
			>
				<SidebarItem
					href={tab.href}
					label={tab.label()}
					onpointerdown={tabDrag.pointerdown(id)}
				>
					<Icon icon={tab.icon} size={20} />
				</SidebarItem>
			</div>
		{/each}
	</div>
{/snippet}

<aside
	bind:this={asideEl}
	data-sidebar
	class={[
		"bg-base-300 flex h-screen w-16 flex-none flex-col items-center pb-4",
		macTrafficLightInset ? "pt-10" : "pt-4",
	]}
	class:dragging={!!reorder.drag}
>
	{@render zone("top")}

	<div class="divider mx-4 my-4 opacity-50"></div>

	<div class="flex min-h-0 w-full flex-1 flex-col items-center">
		{@render zone("middleTop", "mb-2")}
		<div
			bind:this={listEl}
			class="instance-list scrollbar-hide flex min-h-0 flex-1 flex-col gap-2 overflow-x-visible overflow-y-auto px-2"
		>
			{#each orderedPrepared as instance, i (instance.id)}
				<div
					data-id={instance.id}
					class="instance-slot"
					style:transform={reorder.shiftFor(i)}
					class:is-ghost={reorder.drag?.id === instance.id}
				>
					<InstanceMenu {instance}>
						{#snippet target(props)}
							<div {...props}>
								<SidebarInstanceItem
									{instance}
									href={`/instance/${instance.id}`}
									active={page.route.id == "/instance/[id]" &&
										page.params.id == instance.id}
									onpointerdown={reorder.pointerdown(instance.id, i, instance)}
								/>
							</div>
						{/snippet}
					</InstanceMenu>
				</div>
			{/each}

			<button
				type="button"
				class="btn btn-ghost btn-square outline-none"
				aria-label={m.nav_add_instance()}
				title={m.nav_add_instance()}
				onclick={() => (instanceWizardOpen.value = true)}
			>
				<Icon icon={PlusSignIcon} size={20} />
			</button>
		</div>
		{@render zone("middleBottom", "mt-2")}
	</div>

	<div class="divider mx-4 my-4 opacity-50"></div>

	<div class="mt-auto flex flex-col gap-2">
		{@render zone("bottom")}
	</div>

	{#if reorder.drag}
		<div
			class="drag-clone pointer-events-none fixed z-[100]"
			style:top={`${reorder.pointerY - reorder.drag.offsetY}px`}
			style:left={`${reorder.pointerX - reorder.drag.offsetX}px`}
			aria-hidden="true"
			inert
		>
			<SidebarInstanceItem
				instance={reorder.drag.item}
				href={`/instance/${reorder.drag.item.id}`}
				active={true}
			/>
		</div>
	{/if}

	{#if tabDrag.drag}
		{@const tab = tabs[tabDrag.drag.id]}
		<div
			class="drag-clone pointer-events-none fixed z-[100]"
			style:top={`${tabDrag.pointerY - tabDrag.drag.offsetY}px`}
			style:left={`${tabDrag.pointerX - tabDrag.drag.offsetX}px`}
			aria-hidden="true"
			inert
		>
			<SidebarItem href={tab.href} label={tab.label()}>
				<Icon icon={tab.icon} size={20} />
			</SidebarItem>
		</div>
	{/if}
</aside>

<style>
	.instance-slot,
	.tab-slot {
		touch-action: none;
		position: relative;
		z-index: 1;
	}
	/* Transitions only while dragging so the drop reorder is instant (no glitch). */
	.dragging .instance-slot {
		will-change: transform;
		transition: transform 200ms ease;
	}
	.instance-slot.is-ghost,
	.tab-slot.is-ghost {
		z-index: 0;
		opacity: 0.3;
		border-radius: 0.5rem;
	}
	.drag-clone {
		filter: drop-shadow(0 8px 16px rgba(0, 0, 0, 0.45));
		transform: scale(1.08);
		transform-origin: center center;
		opacity: 0.95;
	}
</style>
