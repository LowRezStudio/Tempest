<script lang="ts">
	import {
		CheckIcon,
		ChevronDownIcon,
		ChevronRightIcon,
		CopyIcon,
		TrashIcon,
	} from "@hugeicons/core-free-icons";
	import { createVirtualizer } from "@tanstack/svelte-virtual";
	import { onMount, tick, untrack } from "svelte";
	import { SvelteSet } from "svelte/reactivity";
	import ContextMenu, { type ContextMenuItem } from "$lib/components/ui/ContextMenu.svelte";
	import Icon from "$lib/components/ui/Icon.svelte";
	import JsonTree from "$lib/components/ui/JsonTree.svelte";
	import { m } from "$lib/paraglide/messages";
	import { ansiRuns, normalizeLine, type AnsiRun } from "$lib/utils/ansi";
	import {
		formatLogTime,
		parseLogJson,
		rawLogText,
		summarizeJson,
		type ParsedLogJson,
	} from "$lib/utils/json-log";
	import type { ProcessLog } from "$lib/types/process";

	interface Props {
		logs: ReadonlyArray<ProcessLog>;
		showPrefix?: boolean;
		resetKey?: string;
		onclear?: () => void;
	}

	let { logs, showPrefix = true, resetKey = "", onclear }: Props = $props();

	/** Slack below the last line that still counts as "following the output". */
	const PIN_SLACK = 32;
	const ROW_HEIGHT = 21;
	const PREFIX_COLORS: Record<string, string> = {
		launch: "text-primary",
		rigby: "text-accent",
		"rigby-queue": "text-info",
		mods: "text-success",
		setup: "text-warning",
	};

	interface ParsedEntry {
		log: ProcessLog;
		runs: AnsiRun[];
		json: ParsedLogJson | null;
		summary: string;
		timeLabel: string;
		isoTime: string;
	}

	const parsedCache = new WeakMap<ProcessLog, ParsedEntry>();

	function getParsedEntry(log: ProcessLog): ParsedEntry {
		let entry = parsedCache.get(log);
		if (!entry) {
			const normalized = normalizeLine(log.line);
			const runs = ansiRuns(normalized);
			const plain = runs.map((run) => run.text).join("");
			const json = parseLogJson(plain);
			const summary = json
				? json.prefix
					? `${json.prefix} ${summarizeJson(json.value)}`
					: summarizeJson(json.value)
				: "";
			entry = {
				log,
				runs,
				json,
				summary,
				timeLabel: formatLogTime(log.timestamp),
				isoTime: new Date(log.timestamp).toISOString(),
			};
			parsedCache.set(log, entry);
		}
		return entry;
	}

	let viewport = $state<HTMLDivElement>();
	const expandedIds = new SvelteSet<number>();
	const collapsedIds = new SvelteSet<number>();
	let expandAllActive = $state(false);
	let expandSignal = $state(0);
	let copiedId = $state<number | null>(null);
	let copyTimer: ReturnType<typeof setTimeout> | undefined;
	let contextLog = $state<ProcessLog | null>(null);
	let contextSelectedText = $state("");

	let pinned = true;
	let previousScrollTop = 0;

	const virtualizer = createVirtualizer<HTMLDivElement, HTMLDivElement>({
		count: 0,
		getScrollElement: () => viewport ?? null,
		estimateSize: () => ROW_HEIGHT,
		overscan: 12,
		getItemKey: (index) => logs[index]?.id ?? index,
	});

	$effect(() => {
		const el = viewport;
		const items = logs;
		untrack(() => $virtualizer).setOptions({
			count: items.length,
			getScrollElement: () => el ?? null,
			getItemKey: (index) => items[index]?.id ?? index,
		});
	});

	const virtualItems = $derived($virtualizer.getVirtualItems());
	const totalSize = $derived($virtualizer.getTotalSize());

	function measureRow(node: HTMLDivElement, expanded: boolean) {
		const measure = () => untrack(() => $virtualizer).measureElement(node);
		let observer: ResizeObserver | undefined;

		function sync(isExpanded: boolean) {
			observer?.disconnect();
			observer = undefined;
			measure();
			if (isExpanded) {
				observer = new ResizeObserver(measure);
				observer.observe(node);
			}
		}

		sync(expanded);
		return {
			update: sync,
			destroy() {
				observer?.disconnect();
			},
		};
	}

	function prefixColor(source: string): string {
		if (source.startsWith("game:")) return "text-secondary";
		return PREFIX_COLORS[source] ?? "text-base-content/60";
	}

	function toggleEntry(id: number): void {
		if (window.getSelection()?.toString()) return;
		if (expandAllActive) {
			if (collapsedIds.has(id)) collapsedIds.delete(id);
			else collapsedIds.add(id);
		} else {
			if (expandedIds.has(id)) expandedIds.delete(id);
			else expandedIds.add(id);
		}
	}

	async function copySingle(event: MouseEvent, log: ProcessLog): Promise<void> {
		event.stopPropagation();
		try {
			await navigator.clipboard.writeText(rawLogText(log, showPrefix));
			copiedId = log.id;
			if (copyTimer) clearTimeout(copyTimer);
			copyTimer = setTimeout(() => {
				copiedId = null;
			}, 1500);
		} catch (error) {
			console.error("Failed to copy log:", error);
		}
	}

	function selectedRawLogs(): string | null {
		const selection = window.getSelection();
		if (!selection || selection.rangeCount === 0 || selection.isCollapsed || !viewport) {
			return null;
		}
		const range = selection.getRangeAt(0);
		const rows = viewport.querySelectorAll<HTMLElement>("[data-index]");
		const matched: string[] = [];

		for (const row of rows) {
			if (!range.intersectsNode(row)) continue;
			const log = logs[Number(row.dataset.index)];
			if (log) matched.push(rawLogText(log, showPrefix));
		}

		if (matched.length === 0) return null;
		return matched.join("\n");
	}

	function handleCopyEvent(event: ClipboardEvent): void {
		const raw = selectedRawLogs();
		if (raw === null || !event.clipboardData) return;
		event.preventDefault();
		event.clipboardData.setData("text/plain", raw);
	}

	async function copyText(text: string): Promise<void> {
		if (!text) return;
		try {
			await navigator.clipboard.writeText(text);
		} catch (error) {
			console.error("Failed to copy logs:", error);
		}
	}

	function expandAll(): void {
		expandedIds.clear();
		collapsedIds.clear();
		expandAllActive = true;
		expandSignal += 1;
	}

	function collapseAll(): void {
		expandedIds.clear();
		collapsedIds.clear();
		expandAllActive = false;
	}

	function prepareContextMenu(event: MouseEvent): void {
		const raw = selectedRawLogs();
		contextSelectedText = raw ?? window.getSelection()?.toString() ?? "";
		const row =
			event.target instanceof Element
				? event.target.closest<HTMLElement>("[data-index]")
				: null;
		contextLog = row ? (logs[Number(row.dataset.index)] ?? null) : null;
	}

	const contextMenuItems = $derived.by((): ContextMenuItem[] => {
		const items: ContextMenuItem[] = [];
		const targetLog = contextLog;
		const targetEntry = targetLog ? getParsedEntry(targetLog) : null;

		if (contextSelectedText) {
			const text = contextSelectedText;
			items.push({
				label: m.common_copy(),
				icon: CopyIcon,
				onselect: () => void copyText(text),
			});
		}

		if (targetLog && targetEntry) {
			items.push({
				label: m.logs_copy_line(),
				icon: CopyIcon,
				onselect: () => void copyText(rawLogText(targetLog, showPrefix)),
			});
			if (targetEntry.json) {
				const jsonValue = targetEntry.json.value;
				items.push({
					label: m.logs_copy_json(),
					icon: CopyIcon,
					onselect: () => void copyText(JSON.stringify(jsonValue, null, 2)),
				});
			}
		}

		const allExpanded = logs.length > 0 && expandAllActive && collapsedIds.size === 0;
		const hasAnyExpanded =
			logs.length > 0 &&
			(expandAllActive ? collapsedIds.size < logs.length : expandedIds.size > 0);
		items.push(
			{ type: "separator" },
			{
				label: m.logs_expand_all(),
				icon: ChevronDownIcon,
				disabled: logs.length === 0 || allExpanded,
				onselect: expandAll,
			},
			...(hasAnyExpanded
				? [
						{
							label: m.logs_collapse_all(),
							icon: ChevronRightIcon,
							onselect: collapseAll,
						},
					]
				: []),
			{ type: "separator" },
			{
				label: m.common_copy_all(),
				icon: CopyIcon,
				disabled: logs.length === 0,
				onselect: () =>
					void copyText(logs.map((log) => rawLogText(log, showPrefix)).join("\n")),
			},
			{
				label: m.common_select_all(),
				disabled: logs.length === 0,
				onselect: () => {
					if (viewport) window.getSelection()?.selectAllChildren(viewport);
				},
			},
		);

		if (onclear) {
			items.push(
				{ type: "separator" },
				{
					label: m.common_clear(),
					icon: TrashIcon,
					danger: true,
					onselect: onclear,
				},
			);
		}

		return items;
	});

	function handleScroll(): void {
		const element = viewport;
		if (!element) return;
		const scrollTop = element.scrollTop;
		const atBottom = element.scrollHeight - scrollTop - element.clientHeight <= PIN_SLACK;
		if (scrollTop < previousScrollTop) pinned = false;
		else if (scrollTop > previousScrollTop && atBottom) pinned = true;
		previousScrollTop = scrollTop;
	}

	async function scrollToBottom(): Promise<void> {
		await tick();
		const element = viewport;
		if (!element || !pinned) return;
		element.scrollTop = element.scrollHeight;
		previousScrollTop = element.scrollTop;
		requestAnimationFrame(() => {
			if (!pinned || viewport !== element) return;
			element.scrollTop = element.scrollHeight;
			previousScrollTop = element.scrollTop;
		});
	}

	let lastResetKey: string | undefined;
	$effect(() => {
		const key = resetKey;
		if (lastResetKey !== undefined && lastResetKey !== key) {
			expandedIds.clear();
			collapsedIds.clear();
			expandAllActive = false;
			pinned = true;
			previousScrollTop = 0;
			void scrollToBottom();
		}
		lastResetKey = key;
	});

	$effect(() => {
		void logs.length;
		if (pinned) void scrollToBottom();
	});

	onMount(() => () => {
		if (copyTimer) clearTimeout(copyTimer);
	});
</script>

<div class="bg-base-300 flex h-full min-h-0 flex-col font-mono text-[12px]">
	<ContextMenu items={contextMenuItems} label={m.logs_title()}>
		{#snippet children(triggerProps)}
			<div
				bind:this={viewport}
				{...triggerProps}
				onscroll={handleScroll}
				oncopy={handleCopyEvent}
				oncontextmenu={(event) => {
					prepareContextMenu(event);
					(triggerProps.oncontextmenu as ((event: MouseEvent) => void) | undefined)?.(
						event,
					);
				}}
				tabindex="-1"
				class="min-h-0 flex-1 overflow-x-hidden overflow-y-auto overscroll-contain select-text"
				role="log"
				aria-live="off"
			>
				<div class="relative w-full" style:height="{totalSize}px">
					{#each virtualItems as virtualRow (virtualRow.key)}
						{@const log = logs[virtualRow.index]}
						{#if log}
							{@const entry = getParsedEntry(log)}
							{@const isExpanded = expandAllActive
								? !collapsedIds.has(entry.log.id)
								: expandedIds.has(entry.log.id)}
							{@const source = entry.log.source ?? ""}
							{@const displaySource = entry.log.label ?? source}
							{@const isWarn = entry.log.level === "warn"}
							{@const isError = entry.log.error || entry.log.level === "error"}
							<div
								data-index={virtualRow.index}
								data-log-id={entry.log.id}
								use:measureRow={isExpanded}
								style:transform="translateY({virtualRow.start}px)"
								class={[
									"border-base-content/5 absolute top-0 left-0 w-full border-b",
									isError ? "bg-error/5" : isWarn ? "bg-warning/5" : "",
								]}
							>
								<div
									role="button"
									tabindex="0"
									aria-expanded={isExpanded}
									onclick={() => toggleEntry(entry.log.id)}
									onkeydown={(e) => {
										if (e.key === "Enter" || e.key === " ") {
											e.preventDefault();
											toggleEntry(entry.log.id);
										}
									}}
									class="group hover:bg-base-content/5 flex cursor-pointer items-center gap-1 px-1.5 py-px leading-[18px]"
								>
									<Icon
										icon={isExpanded ? ChevronDownIcon : ChevronRightIcon}
										size={12}
										class="text-base-content/40 shrink-0"
									/>
									<span
										class="text-base-content/40 shrink-0 text-[11px] tabular-nums"
										title={entry.isoTime}
									>
										{entry.timeLabel}
									</span>
									{#if showPrefix && displaySource}
										<span class="shrink-0 {prefixColor(source)}"
											>[{displaySource}]</span
										>
									{/if}
									{#if entry.json}
										<span
											class="text-info/80 shrink-0 text-[10px] font-semibold tracking-wide"
										>
											JSON
										</span>
									{/if}
									<span
										class={[
											"min-w-0 flex-1 truncate",
											isError
												? "text-error"
												: isWarn
													? "text-warning"
													: "text-base-content/90",
										]}
									>
										{#if entry.json}
											{entry.summary}
										{:else}
											{#each entry.runs as run}<span class={run.cls}
													>{run.text}</span
												>{/each}
										{/if}
									</span>
									<button
										type="button"
										class="hover:bg-base-content/10 text-base-content/60 hover:text-base-content flex h-4 w-4 shrink-0 cursor-pointer items-center justify-center rounded opacity-0 transition-opacity group-hover:opacity-100 focus:opacity-100"
										title={m.common_copy()}
										aria-label={m.common_copy()}
										onclick={(e) => copySingle(e, entry.log)}
									>
										{#if copiedId === entry.log.id}
											<Icon icon={CheckIcon} size={11} class="text-success" />
										{:else}
											<Icon icon={CopyIcon} size={11} />
										{/if}
									</button>
								</div>

								{#if isExpanded}
									<div class="bg-base-200/40 overflow-x-auto pr-2 pb-1 pl-5">
										{#if entry.json}
											{#if entry.json.prefix}
												<div
													class="text-base-content/80 break-all whitespace-pre-wrap"
												>
													{entry.json.prefix}
												</div>
											{/if}
											<JsonTree
												value={entry.json.value}
												defaultExpandDepth={expandAllActive ? Infinity : 2}
												{expandSignal}
											/>
										{:else}
											<div
												class="log-body break-words whitespace-pre-wrap"
												class:text-error={entry.log.error}
											>
												{#each entry.runs as run}<span class={run.cls}
														>{run.text}</span
													>{/each}
											</div>
										{/if}
									</div>
								{/if}
							</div>
						{/if}
					{/each}
				</div>
			</div>
		{/snippet}
	</ContextMenu>
</div>

<style>
	.log-body {
		line-height: 17px;
		line-break: anywhere;
	}

	/* The ANSI palette follows the active theme, with bright colors reusing normal slots. */
	:global(.ansi-fg-0) {
		color: color-mix(in oklab, var(--color-base-content) 60%, transparent);
	}
	:global(.ansi-fg-1) {
		color: var(--color-error);
	}
	:global(.ansi-fg-2) {
		color: var(--color-success);
	}
	:global(.ansi-fg-3) {
		color: var(--color-warning);
	}
	:global(.ansi-fg-4) {
		color: var(--color-primary);
	}
	:global(.ansi-fg-5) {
		color: color-mix(in oklab, var(--color-primary) 55%, var(--color-error));
	}
	:global(.ansi-fg-6) {
		color: var(--color-info);
	}
	:global(.ansi-fg-7) {
		color: var(--color-base-content);
	}
	:global(.ansi-bold) {
		font-weight: 600;
	}
	:global(.ansi-dim) {
		opacity: 0.6;
	}
	:global(.ansi-italic) {
		font-style: italic;
	}
	:global(.ansi-underline) {
		text-decoration: underline;
	}
	:global(.ansi-strike) {
		text-decoration: line-through;
	}
</style>
