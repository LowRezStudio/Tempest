<script lang="ts">
	import { Download, Power, PowerOff, RefreshCw, Server } from "@lucide/svelte";
	import Modal from "$lib/components/ui/Modal.svelte";
	import { m } from "$lib/paraglide/messages";
	import { compareSemver } from "$lib/utils/deps";
	import type { ServerModStep } from "$lib/utils/serverMods";

	interface Props {
		open: boolean;
		serverName: string;
		steps: ServerModStep[];
		onconfirm: () => void;
		oncancel: () => void;
	}

	let { open = $bindable(false), serverName, steps, onconfirm, oncancel }: Props = $props();

	const icons = { install: Download, update: RefreshCw, enable: Power, disable: PowerOff };
	const needed = $derived(steps.filter((step) => step.action !== "disable"));
	const downloads = $derived(
		steps.some((step) => step.action === "install" || step.action === "update"),
	);

	function describe(step: ServerModStep): string {
		if (step.action === "install") return m.server_mods_install();
		if (step.action === "enable") return m.server_mods_enable();
		if (step.action === "disable") {
			return step.conflictsWith?.length
				? m.server_mods_disable_conflict({ names: step.conflictsWith.join(", ") })
				: m.server_mods_disable_refused();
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
	icon={Server}
	description={needed.length > 0 ? m.server_mods_description() : m.server_mods_refused()}
	class="max-w-lg"
	onclose={oncancel}
>
	<ul class="flex flex-col gap-1.5">
		{#each steps as step (step.id)}
			{@const Icon = icons[step.action]}
			<li class="bg-base-200 flex items-center gap-3 rounded-lg px-3 py-2.5 text-sm">
				<Icon
					size={16}
					class="shrink-0 {step.action === 'disable' ? 'text-warning' : 'text-primary'}"
				/>
				<div class="min-w-0 flex-1">
					<p class="wrap-break-word">
						<span class="font-semibold">{step.name}</span>
						<span class="ml-1 font-mono text-xs whitespace-nowrap opacity-70"
							>v{step.version}</span
						>
					</p>
					<p class="text-base-content/60 text-xs wrap-break-word">{describe(step)}</p>
				</div>
			</li>
		{/each}
	</ul>

	{#snippet actions()}
		<button
			class="btn btn-ghost"
			type="button"
			onclick={() => {
				oncancel();
				open = false;
			}}
		>
			{m.common_cancel()}
		</button>
		<button
			class="btn btn-primary"
			type="button"
			onclick={() => {
				onconfirm();
				open = false;
			}}
		>
			{downloads ? m.server_mods_install_and_play() : m.server_mods_change_and_play()}
		</button>
	{/snippet}
</Modal>
