<script lang="ts">
	import { CheckIcon, CopyIcon, SearchIcon, TrashIcon } from "@hugeicons/core-free-icons";
	import { Tabs } from "bits-ui";
	import Icon from "$lib/components/ui/Icon.svelte";
	import StructuredLogView from "$lib/components/ui/StructuredLogView.svelte";
	import { m } from "$lib/paraglide/messages";
	import { clearProcessLogs, processLogs } from "$lib/stores/processes.svelte";
	import { plainLogText, rawLogText } from "$lib/utils/json-log";
	import type { ProcessLog } from "$lib/types/process";

	const plainTextCache = new WeakMap<ProcessLog, string>();

	function searchableText(log: ProcessLog): string {
		let text = plainTextCache.get(log);
		if (text === undefined) {
			text = plainLogText(log.line).toLowerCase();
			plainTextCache.set(log, text);
		}
		return text;
	}

	let activeSource = $state("all");
	let query = $state("");
	let copyStatus = $state<"idle" | "copied" | "failed">("idle");

	async function handleCopy() {
		const textToCopy = filteredLogs
			.map((log) => rawLogText(log, activeSource === "all"))
			.join("\n");
		try {
			await navigator.clipboard.writeText(textToCopy);
			copyStatus = "copied";
		} catch (error) {
			console.error("Failed to copy logs:", error);
			copyStatus = "failed";
		}
		setTimeout(() => {
			copyStatus = "idle";
		}, 2000);
	}

	const uniqueSources = $derived.by(() => {
		const seen = new Map<string, string | undefined>();
		for (const log of processLogs.value) {
			if (log.source && !seen.has(log.source)) {
				seen.set(log.source, log.label);
			}
		}
		return [...seen.entries()].map(([value, label]) => ({ value, label }));
	});

	const tabs = $derived([
		{ name: m.logs_filter_all(), value: "all" },
		...uniqueSources.map(({ value, label }) => ({ name: sourceName(value, label), value })),
	]);

	const sourceLogs = $derived(
		activeSource === "all"
			? processLogs.value
			: processLogs.value.filter((log) => log.source === activeSource),
	);
	const needle = $derived(query.trim().toLowerCase());
	// Against the text as shown: escape codes can split a word in the raw line.
	const filteredLogs = $derived(
		needle ? sourceLogs.filter((log) => searchableText(log).includes(needle)) : sourceLogs,
	);

	$effect(() => {
		if (activeSource !== "all" && !uniqueSources.some((s) => s.value === activeSource)) {
			activeSource = "all";
		}
	});

	function sourceName(source: string, label?: string): string {
		if (label) return label;
		switch (source) {
			case "launch": {
				return m.logs_filter_launch();
			}
			case "rigby": {
				return m.logs_filter_rigby();
			}
			case "rigby-queue": {
				return m.logs_filter_rigby_queue();
			}
			case "mods": {
				return m.logs_filter_mods();
			}
			default: {
				return source;
			}
		}
	}
</script>

<div class="flex h-full flex-col gap-2 overflow-hidden p-4">
	<div class="border-base-300 flex shrink-0 items-center justify-between gap-2 border-b">
		<Tabs.Root value={activeSource} onValueChange={(source) => (activeSource = source)}>
			<Tabs.List class="tabs tabs-border">
				{#each tabs as tab (tab.value)}
					<Tabs.Trigger value={tab.value} class="tab data-[state=active]:tab-active">
						{tab.name}
					</Tabs.Trigger>
				{/each}
			</Tabs.List>
		</Tabs.Root>
		<div class="flex items-center gap-1 pb-1">
			<button
				class="btn btn-ghost btn-sm"
				onclick={handleCopy}
				disabled={filteredLogs.length === 0}
			>
				{#if copyStatus === "copied"}
					<Icon icon={CheckIcon} size={14} class="text-success" />
					{m.common_copied()}
				{:else if copyStatus === "failed"}
					{m.common_copy_failed()}
				{:else}
					<Icon icon={CopyIcon} size={14} />
					{m.common_copy_all()}
				{/if}
			</button>
			<button
				class="btn btn-ghost btn-sm"
				onclick={clearProcessLogs}
				disabled={processLogs.value.length === 0}
			>
				<Icon icon={TrashIcon} size={14} />
				{m.common_clear()}
			</button>
		</div>
	</div>

	<div
		data-panel
		class="bg-base-200 border-base-300 rounded-box min-h-0 flex-1 overflow-hidden border"
	>
		<StructuredLogView
			logs={filteredLogs}
			showPrefix={activeSource === "all"}
			resetKey={`${activeSource}:${needle}`}
			onclear={processLogs.value.length > 0 ? clearProcessLogs : undefined}
		/>
	</div>
	<label class="input input-sm w-full shrink-0">
		<Icon icon={SearchIcon} size={14} class="opacity-50" />
		<input
			type="search"
			class="grow"
			placeholder={m.common_search()}
			aria-label={m.common_search()}
			bind:value={query}
		/>
		{#if needle}
			<span class="text-base-content/60 shrink-0 text-xs tabular-nums">
				{filteredLogs.length} / {sourceLogs.length}
			</span>
		{/if}
	</label>
</div>
