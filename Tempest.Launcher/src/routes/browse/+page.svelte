<script lang="ts">
	import { goto } from "$app/navigation";
	import RepoBrowser from "$lib/components/mods/RepoBrowser.svelte";
	import { browseFilter, browsePageState } from "$lib/mods/browse.svelte";
	import { createModsQuery } from "$lib/queries/mods";
	import { prefetchRepoDiscover } from "$lib/queries/repo";
	import { preparedInstances } from "$lib/stores/instance.svelte";
	import { processesList } from "$lib/stores/processes.svelte";

	const singleInstance = $derived(
		preparedInstances.value.length === 1 ? preparedInstances.value[0] : undefined,
	);
	const modsQuery = createModsQuery(() => singleInstance?.path ?? "");
	const isRunning = $derived(
		singleInstance
			? processesList.value.some((p) => p.instance?.id === singleInstance.id)
			: false,
	);

	let scrollEl = $state<HTMLDivElement | null>(null);

	$effect(() => {
		prefetchRepoDiscover(browseFilter.sort);
	});

	// Restore scroll position when returning to /browse from another route.
	let restoredMountScroll = false;
	let restoringScroll = false;
	$effect(() => {
		if (restoredMountScroll || !scrollEl) return;
		restoredMountScroll = true;
		const target = browsePageState.scrollTop;
		if (target > 0) {
			restoringScroll = true;
			requestAnimationFrame(() => {
				if (scrollEl) scrollEl.scrollTop = target;
				restoringScroll = false;
			});
		}
	});

	function openRepoMod(modId: string) {
		if (scrollEl) {
			browsePageState.scrollTop = scrollEl.scrollTop;
		}
		const suffix = singleInstance
			? `?${new URLSearchParams({ instance: singleInstance.id })}`
			: "";
		void goto(`/browse/${encodeURIComponent(modId)}${suffix}`);
	}
</script>

<div
	bind:this={scrollEl}
	onscroll={() => {
		if (scrollEl && !restoringScroll) browsePageState.scrollTop = scrollEl.scrollTop;
	}}
	class="h-full [scrollbar-gutter:stable] overflow-x-hidden overflow-y-auto"
>
	<div class="mx-auto w-full max-w-7xl px-6 py-6">
		<RepoBrowser
			gamePath={singleInstance?.path}
			patch={singleInstance?.version}
			installed={modsQuery.data ?? []}
			{isRunning}
			scrollElement={scrollEl}
			bind:selectedPatch={browsePageState.selectedPatch}
			onOpenDetails={openRepoMod}
		/>
	</div>
</div>
