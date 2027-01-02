<script lang="ts">
	import { goto } from "$app/navigation";
	import { page } from "$app/state";
	import RepoModContent from "$lib/components/mods/RepoModContent.svelte";
	import { browseFilter, browsePageState } from "$lib/mods/browse.svelte";
	import { createModsQuery } from "$lib/queries/mods";
	import { instanceMap, preparedInstances } from "$lib/stores/instance.svelte";
	import { goBack } from "$lib/stores/navigation";
	import { processesList } from "$lib/stores/processes.svelte";

	const modId = $derived(page.params.id ?? null);
	const instanceId = $derived(page.url.searchParams.get("instance"));
	const instance = $derived(
		instanceId
			? instanceMap.value[instanceId]
			: preparedInstances.value.length === 1
				? preparedInstances.value[0]
				: undefined,
	);
	const modsQuery = createModsQuery(() => instance?.path ?? "");
	const installedMod = $derived(
		modId && instance ? modsQuery.data?.find((mod) => mod.Id === modId) : undefined,
	);
	const isRunning = $derived(
		instance ? processesList.value.some((p) => p.instance?.id === instance.id) : false,
	);

	let repoModTab = $state<"readme" | "versions" | "files" | "delta-edits" | "lua-scripts">(
		"readme",
	);

	$effect(() => {
		const requested = page.url.searchParams.get("tab");
		if (requested === "versions" || requested === "readme") {
			repoModTab = requested;
		}
	});

	function handleKeydown(event: KeyboardEvent) {
		if (event.key !== "Escape") return;
		if (
			document.querySelector('[role="dialog"]') ||
			document.querySelector('[data-popover-menu][data-state="open"]')
		) {
			return;
		}
		const target = event.target;
		if (
			target instanceof HTMLInputElement ||
			target instanceof HTMLTextAreaElement ||
			target instanceof HTMLSelectElement
		) {
			return;
		}
		event.preventDefault();
		goBack(
			instanceId && instance
				? `/instance/${encodeURIComponent(instance.id)}?tab=browse`
				: "/browse",
		);
	}
</script>

<svelte:window onkeydown={handleKeydown} />

<div class="h-full [scrollbar-gutter:stable] overflow-x-hidden overflow-y-auto">
	<div class="mx-auto w-full max-w-5xl px-5 py-4">
		<RepoModContent
			active={true}
			{modId}
			bind:tab={repoModTab}
			gamePath={instance?.path}
			patch={instance?.version ?? browsePageState.selectedPatch}
			installedVersion={installedMod?.Version}
			{installedMod}
			{isRunning}
			showHeading
			onSelectMod={(nextId) => {
				const suffix = instance ? `?${new URLSearchParams({ instance: instance.id })}` : "";
				void goto(`/browse/${encodeURIComponent(nextId)}${suffix}`);
			}}
			onFilterTag={(tag) => {
				browseFilter.tag = tag;
				goBack("/browse");
			}}
		/>
	</div>
</div>
