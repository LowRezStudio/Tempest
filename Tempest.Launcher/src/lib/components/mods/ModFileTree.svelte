<script lang="ts">
	import {
		CheckIcon,
		ChevronDownIcon,
		ChevronRightIcon,
		CodeXmlIcon,
		CopyIcon,
		CpuIcon,
		FileIcon,
		FileTextIcon,
		FileXIcon,
		FolderIcon,
		PackageIcon,
		SearchIcon,
	} from "@hugeicons/core-free-icons";
	import hljs from "highlight.js/lib/common";
	import Icon, { type IconData } from "$lib/components/ui/Icon.svelte";
	import { m } from "$lib/paraglide/messages";
	import { invoke } from "$lib/platform/api";

	interface Props {
		files: string[];
		basePath?: string;
		displayBasePath?: string;
		modId?: string;
		storePath?: string;
		ownedFiles?: string[];
	}

	let { files, basePath, displayBasePath, modId, storePath, ownedFiles = [] }: Props = $props();

	let filter = $state("");
	let collapsedDirs = $state<Set<string>>(new Set());
	let expandedFiles = $state<Set<string>>(new Set());
	let fileContents = $state<Map<string, { loading: boolean; text: string; error: string }>>(
		new Map(),
	);
	let copiedKey = $state<string | null>(null);

	function normalizePath(path: string): string {
		return path.replaceAll("\\", "/");
	}

	const TEXT_PREVIEW_EXTS = new Set([
		".txt",
		".ini",
		".cfg",
		".log",
		".json",
		".toml",
		".yaml",
		".yml",
		".xml",
		".csv",
		".md",
		".lua",
	]);

	function getExt(name: string): string {
		const dot = name.lastIndexOf(".");
		return dot > 0 ? name.slice(dot).toLowerCase() : "";
	}

	function isTextPreviewable(name: string): boolean {
		return TEXT_PREVIEW_EXTS.has(getExt(name));
	}

	function highlightLanguage(name: string): string | null {
		const ext = getExt(name);
		const map: Record<string, string> = {
			".lua": "lua",
			".json": "json",
			".xml": "xml",
			".ini": "ini",
			".cfg": "ini",
			".toml": "ini",
			".yaml": "yaml",
			".yml": "yaml",
		};
		const lang = map[ext];
		return lang && hljs.getLanguage(lang) ? lang : null;
	}

	function highlightCode(text: string, name: string): string | null {
		const language = highlightLanguage(name);
		if (!language) return null;
		return hljs.highlight(text, { language, ignoreIllegals: true }).value;
	}

	function fileVisual(name: string): { icon: IconData; color: string; badge: string } {
		const ext = getExt(name);
		if (ext === ".dll" || ext === ".exe") {
			return { icon: CpuIcon, color: "text-error", badge: ext.slice(1).toUpperCase() };
		}
		if (ext === ".lua") {
			const isTypes = name.toLowerCase().endsWith(".d.lua");
			return {
				icon: CodeXmlIcon,
				color: isTypes ? "text-base-content/60" : "text-warning",
				badge: "LUA",
			};
		}
		if (ext === ".upk" || ext === ".u" || ext === ".umap" || ext === ".tfc" || ext === ".udk") {
			return {
				icon: PackageIcon,
				color: "text-primary/80",
				badge: ext.slice(1).toUpperCase(),
			};
		}
		if (TEXT_PREVIEW_EXTS.has(ext)) {
			return {
				icon: FileTextIcon,
				color: "text-base-content/75",
				badge: ext.slice(1).toUpperCase(),
			};
		}
		return {
			icon: FileIcon,
			color: "text-base-content/50",
			badge: ext ? ext.slice(1).toUpperCase() : "",
		};
	}

	interface TreeNode {
		name: string;
		pathKey: string;
		children?: TreeNode[];
		isFile: boolean;
		fullPath?: string;
		transferred?: boolean;
		fileCount: number;
	}

	const filteredFiles = $derived.by(() => {
		const q = filter.trim().toLowerCase();
		if (!q) return files;
		return files.filter((f) => normalizePath(f).toLowerCase().includes(q));
	});

	function buildFileTree(list: string[], rootPath: string | undefined): TreeNode[] {
		const root: TreeNode = {
			name: "root",
			pathKey: "",
			children: [],
			isFile: false,
			fileCount: 0,
		};

		const ownedSet = new Set(ownedFiles.map((f) => normalizePath(f).toLowerCase()));

		let normalizedBase = "";
		if (rootPath) {
			normalizedBase = normalizePath(rootPath);
			if (!normalizedBase.endsWith("/")) normalizedBase += "/";
		}

		for (const file of list) {
			let normalized = normalizePath(file);
			if (normalizedBase && normalized.startsWith(normalizedBase)) {
				normalized = normalized.slice(normalizedBase.length);
			}
			const parts = normalized.split("/").filter(Boolean);
			let current = root;
			let runningKey = "";

			for (let i = 0; i < parts.length; i++) {
				const part = parts[i]!;
				const isLast = i === parts.length - 1;
				runningKey = runningKey ? `${runningKey}/${part}` : part;

				if (!current.children) current.children = [];

				let found = current.children.find(
					(child) => child.name === part && child.isFile === isLast,
				);
				if (!found) {
					const fullPath = isLast ? file : undefined;
					// INI files use merge/patch system, not ownership transfer.
					const isIni = isLast && fullPath?.toLowerCase().endsWith(".ini");
					const normalizedFullPath = normalizePath(fullPath ?? "").toLowerCase();
					const isTransferred =
						isLast && !isIni ? !ownedSet.has(normalizedFullPath) : false;
					found = {
						name: part,
						pathKey: runningKey,
						isFile: isLast,
						fullPath,
						transferred: isTransferred,
						fileCount: isLast ? 1 : 0,
					};
					if (!isLast) found.children = [];
					current.children.push(found);
				}
				current = found;
			}
		}

		function finalize(nodes: TreeNode[]): { nodes: TreeNode[]; count: number } {
			let total = 0;
			nodes.sort((a, b) => {
				if (a.isFile !== b.isFile) return a.isFile ? 1 : -1;
				return a.name.localeCompare(b.name);
			});
			for (const node of nodes) {
				if (node.children) {
					const res = finalize(node.children);
					node.fileCount = res.count;
					total += res.count;
				} else {
					total += 1;
				}
			}
			return { nodes, count: total };
		}

		return finalize(root.children ?? []).nodes;
	}

	const tree = $derived(buildFileTree(filteredFiles, displayBasePath ?? basePath));
	const allDirKeys = $derived.by(() => {
		const keys: string[] = [];
		function walk(nodes: TreeNode[]) {
			for (const n of nodes) {
				if (!n.isFile) {
					keys.push(n.pathKey);
					if (n.children) walk(n.children);
				}
			}
		}
		walk(tree);
		return keys;
	});
	const anyExpandedDir = $derived(allDirKeys.some((k) => !collapsedDirs.has(k)));
	const showFilter = $derived(files.length > 6);

	function toggleDir(pathKey: string) {
		const next = new Set(collapsedDirs);
		if (next.has(pathKey)) next.delete(pathKey);
		else next.add(pathKey);
		collapsedDirs = next;
	}

	function toggleAllDirs() {
		collapsedDirs = anyExpandedDir ? new Set(allDirKeys) : new Set();
	}

	async function toggleFile(path: string, name: string) {
		if (!isTextPreviewable(name)) return;
		const next = new Set(expandedFiles);
		if (next.has(path)) {
			next.delete(path);
			expandedFiles = next;
			return;
		}
		next.add(path);
		expandedFiles = next;

		if (fileContents.has(path)) return;

		fileContents.set(path, { loading: true, text: "", error: "" });
		fileContents = new Map(fileContents);
		try {
			const { text: raw, truncated } = await invoke("mods:read-file", {
				basePath: basePath ?? "",
				modId,
				path,
				storePath,
			});
			const text = truncated ? `${raw}${m.mod_details_file_truncated()}` : raw;
			fileContents.set(path, { loading: false, text, error: "" });
		} catch (error) {
			fileContents.set(path, {
				loading: false,
				text: "",
				error: error instanceof Error ? error.message : String(error),
			});
		}
		fileContents = new Map(fileContents);
	}

	async function copyText(key: string, text: string) {
		try {
			await navigator.clipboard.writeText(text);
			copiedKey = key;
			setTimeout(() => {
				if (copiedKey === key) copiedKey = null;
			}, 1500);
		} catch {
			// Ignore clipboard failures.
		}
	}
</script>

{#snippet renderNode(node: TreeNode, depth: number)}
	{#if node.isFile}
		{@const previewable = isTextPreviewable(node.name)}
		{@const key = node.fullPath ?? node.name}
		{@const isOpen = expandedFiles.has(key)}
		{@const state = fileContents.get(key)}
		{@const visual = fileVisual(node.name)}
		<div class="border-base-300/40 border-t first:border-t-0">
			{#if previewable}
				<button
					type="button"
					class="hover:bg-base-300/50 flex w-full cursor-pointer items-center gap-2 py-1.5 pr-3 text-left font-mono text-xs transition-colors select-none {node.transferred
						? 'line-through opacity-45'
						: ''}"
					style="padding-left: {depth * 14 + 10}px"
					title={node.fullPath}
					onclick={() => toggleFile(key, node.name)}
				>
					<Icon
						icon={isOpen ? ChevronDownIcon : ChevronRightIcon}
						size={12}
						class="text-base-content/50 shrink-0"
					/>
					<Icon icon={visual.icon} size={14} class="shrink-0 {visual.color}" />
					<span class="min-w-0 flex-1 truncate">{node.name}</span>
					{#if visual.badge}
						<span
							class="text-base-content/45 shrink-0 font-mono text-[10px] tracking-wide"
						>
							{visual.badge}
						</span>
					{/if}
				</button>
				{#if isOpen}
					<div class="px-2.5 pb-2">
						<div
							class="bg-base-100 border-base-300 rounded-field overflow-hidden border"
						>
							<div
								class="bg-base-200/70 border-base-300 flex items-center justify-between gap-2 border-b px-2.5 py-1 text-[11px]"
							>
								<span class="text-base-content/60 truncate font-mono">
									{node.name}
								</span>
								{#if state?.text}
									<button
										type="button"
										class="btn btn-ghost btn-xs h-5 min-h-0 gap-1 px-1.5 text-[10px]"
										onclick={() => void copyText(key, state.text)}
									>
										<Icon
											icon={copiedKey === key ? CheckIcon : CopyIcon}
											size={11}
										/>
										{copiedKey === key ? "Copied" : "Copy"}
									</button>
								{/if}
							</div>
							{#if state?.loading}
								<div
									class="text-base-content/60 flex items-center gap-2 px-3 py-2.5 text-xs"
								>
									<span class="loading loading-spinner loading-xs"></span>
									{m.common_loading()}
								</div>
							{:else if state?.error}
								<div
									class="bg-error/10 text-error px-3 py-2 font-mono text-xs break-words"
								>
									{m.mod_details_file_read_failed({ error: state.error })}
								</div>
							{:else if state?.text !== undefined}
								{#if state.text.length === 0}
									<div class="text-base-content/50 px-3 py-2.5 text-xs italic">
										{m.mod_details_file_empty()}
									</div>
								{:else}
									{@const highlighted = highlightCode(state.text, node.name)}
									{#if highlighted !== null}
										<div class="prose max-w-none">
											<pre
												class="m-0! max-h-64 overflow-auto rounded-none! border-0! bg-transparent! px-3! py-2.5! font-mono text-[11px] leading-relaxed select-text"><code
													class="hljs">{@html highlighted}</code
												></pre>
										</div>
									{:else}
										<pre
											class="text-base-content max-h-64 overflow-auto px-3 py-2.5 font-mono text-[11px] leading-relaxed break-words whitespace-pre-wrap select-text">{state.text}</pre>
									{/if}
								{/if}
							{/if}
						</div>
					</div>
				{/if}
			{:else}
				<div
					class="flex items-center gap-2 py-1.5 pr-3 font-mono text-xs select-none {node.transferred
						? 'line-through opacity-45'
						: ''}"
					style="padding-left: {depth * 14 + 28}px"
					title={node.fullPath}
				>
					<Icon icon={visual.icon} size={14} class="shrink-0 {visual.color}" />
					<span class="min-w-0 flex-1 truncate">{node.name}</span>
					{#if visual.badge}
						<span
							class="text-base-content/45 shrink-0 font-mono text-[10px] tracking-wide"
						>
							{visual.badge}
						</span>
					{/if}
				</div>
			{/if}
		</div>
	{:else}
		{@const isOpen = filter.trim().length > 0 || !collapsedDirs.has(node.pathKey)}
		<div class="border-base-300/40 border-t first:border-t-0">
			<button
				type="button"
				class="hover:bg-base-300/40 text-base-content/85 flex w-full cursor-pointer items-center gap-2 py-1.5 pr-3 text-left font-mono text-xs font-semibold transition-colors select-none"
				style="padding-left: {depth * 14 + 10}px"
				onclick={() => toggleDir(node.pathKey)}
			>
				<Icon
					icon={isOpen ? ChevronDownIcon : ChevronRightIcon}
					size={12}
					class="text-base-content/50 shrink-0"
				/>
				<Icon icon={FolderIcon} size={14} class="text-base-content/60 shrink-0" />
				<span class="min-w-0 flex-1 truncate">{node.name}</span>
				<span class="text-base-content/40 shrink-0 text-[10px] font-normal tabular-nums">
					{node.fileCount}
				</span>
			</button>
			{#if isOpen && node.children}
				<div>
					{#each node.children as child (child.pathKey + (child.isFile ? ":f" : ":d"))}
						{@render renderNode(child, depth + 1)}
					{/each}
				</div>
			{/if}
		</div>
	{/if}
{/snippet}

{#if files.length === 0}
	<div
		class="bg-base-200 border-base-300 rounded-box text-base-content/50 flex flex-col items-center justify-center gap-2 border py-10 text-center text-sm"
	>
		<Icon icon={FileXIcon} size={24} class="opacity-60" />
		{m.mod_no_files()}
	</div>
{:else}
	<div class="bg-base-200 border-base-300 rounded-box flex flex-col overflow-hidden border">
		<!-- Compact toolbar matching the rest of the mod page -->
		<div
			class="border-base-300 bg-base-200/80 flex items-center gap-2 border-b px-3 py-1.5 text-xs"
		>
			<span class="text-base-content/60 shrink-0 tabular-nums">
				{#if filter.trim()}
					{filteredFiles.length}/{files.length}
				{:else}
					{files.length} {files.length === 1 ? "file" : "files"}
				{/if}
			</span>
			{#if showFilter}
				<label
					class="input input-xs bg-base-100/80 border-base-300 ml-auto flex max-w-52 min-w-0 flex-1 items-center gap-1.5"
				>
					<Icon icon={SearchIcon} size={12} class="text-base-content/45 shrink-0" />
					<input
						type="search"
						bind:value={filter}
						placeholder="Filter files…"
						class="min-w-0 flex-1 bg-transparent text-xs outline-none"
					/>
				</label>
			{/if}
			{#if allDirKeys.length > 0 && !filter.trim()}
				<button
					type="button"
					class="btn btn-ghost btn-xs text-base-content/60 hover:text-base-content {showFilter
						? ''
						: 'ml-auto'} h-6 min-h-0 px-1.5 text-[11px] font-normal"
					onclick={toggleAllDirs}
				>
					{anyExpandedDir ? "Collapse" : "Expand"}
				</button>
			{/if}
		</div>

		{#if tree.length === 0}
			<div class="text-base-content/50 py-6 text-center text-xs">
				No files match "{filter.trim()}".
			</div>
		{:else}
			<div class="max-h-[26rem] overflow-y-auto">
				{#each tree as node (node.pathKey + (node.isFile ? ":f" : ":d"))}
					{@render renderNode(node, 0)}
				{/each}
			</div>
		{/if}
	</div>
{/if}
