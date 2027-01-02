<script lang="ts">
	import { goto } from "$app/navigation";
	import { CopyIcon, PackageIcon } from "@hugeicons/core-free-icons";
	import FieldError from "$lib/components/ui/FieldError.svelte";
	import Icon from "$lib/components/ui/Icon.svelte";
	import Modal from "$lib/components/ui/Modal.svelte";
	import SwitchRow from "$lib/components/ui/SwitchRow.svelte";
	import { duplicateInstance } from "$lib/core/instance-duplicate";
	import { describeError } from "$lib/core/mods";
	import { m } from "$lib/paraglide/messages";
	import { freeLabel } from "$lib/stores/instance.svelte";
	import type { Instance } from "$lib/types/instance";

	interface Props {
		open: boolean;
		instance: Instance;
	}

	let { open = $bindable(), instance }: Props = $props();

	let name = $state("");
	let copyMods = $state(true);
	let busy = $state(false);
	let error = $state("");

	$effect(() => {
		if (open) return;
		name = "";
		copyMods = true;
		error = "";
	});

	async function duplicate() {
		if (busy) return;
		busy = true;
		error = "";
		try {
			const label = name.trim() || freeLabel(instance.label);
			const { id } = await duplicateInstance(instance, label, { copyMods });
			open = false;
			void goto(`/instance/${id}`);
		} catch (error_) {
			error = describeError(error_);
		} finally {
			busy = false;
		}
	}
</script>

<Modal
	bind:open
	title={m.instance_duplicate_title({ name: instance.label })}
	icon={CopyIcon}
	description={m.instance_duplicate_description()}
	class="max-w-md"
	onsubmit={duplicate}
>
	<div class="flex flex-col gap-3">
		<label class="flex flex-col gap-1">
			<span class="text-base-content/60 text-xs">{m.instance_name()}</span>
			<input
				type="text"
				class="input input-sm w-full"
				bind:value={name}
				placeholder={freeLabel(instance.label)}
				disabled={busy}
			/>
		</label>
		<SwitchRow
			bind:checked={copyMods}
			icon={PackageIcon}
			title={m.instance_duplicate_mods()}
			disabled={busy}
		/>
		{#if error}
			<FieldError
				title={m.instance_duplicate_failed({ name: instance.label })}
				message={error}
			/>
		{/if}
	</div>

	{#snippet actions()}
		<button
			class="btn btn-ghost btn-sm"
			type="button"
			onclick={() => (open = false)}
			disabled={busy}
		>
			{m.common_cancel()}
		</button>
		<button class="btn btn-primary btn-sm" type="submit" disabled={busy}>
			{#if busy}
				<span class="loading loading-spinner loading-xs"></span>
			{:else}
				<Icon icon={CopyIcon} size={14} />
			{/if}
			{m.instancemenu_duplicate()}
		</button>
	{/snippet}
</Modal>
