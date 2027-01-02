<script lang="ts">
	import {
		ArrowRightIcon,
		CopyIcon,
		Delete02Icon,
		DownloadIcon,
		PowerIcon,
		PowerOffIcon,
		RefreshCwIcon,
		ServerIcon,
	} from "@hugeicons/core-free-icons";
	import Icon from "$lib/components/ui/Icon.svelte";
	import Modal from "$lib/components/ui/Modal.svelte";
	import SwitchRow from "$lib/components/ui/SwitchRow.svelte";
	import { createModMetaLookup } from "$lib/mods/modIcons.svelte";
	import { m } from "$lib/paraglide/messages";
	import { compareSemver } from "$lib/utils/deps";
	import { isRefused } from "$lib/utils/serverMods";
	import ModAvatar from "./ModAvatar.svelte";
	import type { ServerModsChoice, ServerModsQuestion } from "$lib/mods/ui.svelte";
	import type { ServerModStep } from "$lib/utils/serverMods";

	interface Props extends ServerModsQuestion {
		open: boolean;
		onconfirm: (choice: ServerModsChoice) => void;
		oncancel: () => void;
	}

	let {
		open = $bindable(false),
		serverName,
		steps,
		separable,
		otherName,
		gamePath,
		onconfirm,
		oncancel,
	}: Props = $props();

	/** Refused mods to delete rather than turn off */
	let deleted = $state<string[]>([]);
	let separate = $state(false);

	$effect(() => {
		if (!open) return;
		deleted = [];
		separate = separable;
	});

	// An instance that is already there has mods of its own; these changes are not made.
	const unused = $derived(separate && !!otherName);

	const lookup = createModMetaLookup(
		() => gamePath ?? "",
		() => steps.map((step) => step.id),
		() => open,
	);

	const icons = {
		install: DownloadIcon,
		update: RefreshCwIcon,
		enable: PowerIcon,
		disable: PowerOffIcon,
		remove: Delete02Icon,
	};
	const badgeTones = {
		install: "bg-primary text-primary-content",
		update: "bg-primary text-primary-content",
		enable: "bg-success text-success-content",
		disable: "bg-warning text-warning-content",
		remove: "bg-error text-error-content",
	};
	const needed = $derived(steps.filter((step) => !isRefused(step)));
	const downloads = $derived(
		steps.some((step) => step.action === "install" || step.action === "update"),
	);

	function describe(step: ServerModStep): string {
		if (step.action === "install") return m.server_mods_install();
		if (step.action === "enable") return m.server_mods_enable();
		if (step.action === "disable") {
			return step.conflictsWith?.length
				? m.server_mods_disable_conflict({ names: step.conflictsWith.join(", ") })
				: m.server_mods_not_allowed();
		}
		const from = step.installedVersion ?? "";
		const order = compareSemver(step.version, from);
		if (order === 0) return m.server_mods_reinstall();
		return order > 0
			? m.server_mods_update({ version: from })
			: m.server_mods_go_back({ version: from });
	}
</script>

<Modal
	bind:open
	title={m.server_mods_title({ name: serverName })}
	icon={ServerIcon}
	description={needed.length > 0 ? m.server_mods_description() : m.server_mods_refused()}
	class="max-w-lg"
	onclose={oncancel}
>
	<ul class={["flex flex-col gap-2 transition-opacity", unused && "opacity-50"]} inert={unused}>
		{#each steps as step (step.id)}
			{@const action = isRefused(step) && deleted.includes(step.id) ? "remove" : step.action}
			<li
				data-panel
				class="bg-base-200 border-base-300 rounded-box flex items-center gap-3 border px-3.5 py-2.5 text-sm"
			>
				<div class="relative shrink-0">
					<ModAvatar src={lookup.iconOf(step.id)} size={40} />
					<span
						class={[
							"border-base-200 absolute -right-1 -bottom-1 flex size-5 items-center justify-center rounded-full border-2",
							badgeTones[action],
						]}
					>
						<Icon icon={icons[action]} size={10} />
					</span>
				</div>
				<div class="min-w-0 flex-1">
					<p class="flex flex-wrap items-center gap-1.5 wrap-break-word">
						<span class="font-semibold">{step.name}</span>
						{#if step.installedVersion && step.installedVersion !== step.version && (step.action === "update" || step.action === "install")}
							<span
								class="text-base-content/55 flex items-center gap-1 font-mono text-xs whitespace-nowrap"
							>
								v{step.installedVersion}
								<Icon icon={ArrowRightIcon} size={10} />
								<span class="text-base-content/80">v{step.version}</span>
							</span>
						{:else}
							<span class="text-base-content/55 font-mono text-xs whitespace-nowrap">
								v{step.version}
							</span>
						{/if}
					</p>
					<p class="text-base-content/60 text-xs wrap-break-word">{describe(step)}</p>
				</div>
				{#if isRefused(step)}
					<div class="join shrink-0" role="group" aria-label={step.name}>
						<button
							class={[
								"btn btn-xs join-item",
								!deleted.includes(step.id) && "btn-primary",
							]}
							type="button"
							aria-pressed={!deleted.includes(step.id)}
							onclick={() => (deleted = deleted.filter((id) => id !== step.id))}
						>
							{m.server_mods_turn_off()}
						</button>
						<button
							class={[
								"btn btn-xs join-item",
								deleted.includes(step.id) && "btn-error",
							]}
							type="button"
							aria-pressed={deleted.includes(step.id)}
							onclick={() => (deleted = [...new Set([...deleted, step.id])])}
						>
							{m.common_delete()}
						</button>
					</div>
				{/if}
			</li>
		{/each}
	</ul>

	{#if separable}
		<div class="mt-3">
			<SwitchRow
				bind:checked={separate}
				icon={CopyIcon}
				title={m.server_mods_separate()}
				hint={otherName
					? m.server_mods_separate_existing({ server: serverName, name: otherName })
					: m.server_mods_separate_new({ server: serverName })}
			/>
		</div>
	{/if}

	{#snippet actions()}
		<button
			class="btn btn-ghost btn-sm"
			type="button"
			onclick={() => {
				oncancel();
				open = false;
			}}
		>
			{m.common_cancel()}
		</button>
		<button
			class="btn btn-primary btn-sm"
			type="button"
			onclick={() => {
				onconfirm({
					steps: steps.map((step) =>
						isRefused(step) && deleted.includes(step.id)
							? { ...step, action: "remove" }
							: step,
					),
					separate,
				});
				open = false;
			}}
		>
			{#if unused}
				{m.common_play()}
			{:else}
				{downloads ? m.server_mods_install_and_play() : m.server_mods_change_and_play()}
			{/if}
		</button>
	{/snippet}
</Modal>
