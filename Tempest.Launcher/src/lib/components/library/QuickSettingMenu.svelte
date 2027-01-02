<script lang="ts" module>
	export type QuickSettingOption = {
		value: string;
		title: string;
		hint?: string;
		disabled?: boolean;
	};

	/** Quiet until pointed at or open, so a row of them reads as one line */
	export const chipClass =
		"hover:bg-base-content/10 data-[state=open]:bg-base-content/10 rounded-field flex h-7 cursor-pointer items-center gap-1.5 px-2 text-xs font-medium transition-colors";

	/**
	 * For a menu's onCloseAutoFocus: handing the focus back to its chip would close the menu
	 * that was opened instead.
	 * @param event - The event.
	 */
	export const keepsFocus = (event: Event) => {
		if (document.querySelector("[data-popover-menu][data-state='open']")) {
			event.preventDefault();
		}
	};
</script>

<script lang="ts">
	import { CheckIcon, ChevronDownIcon, SettingsIcon } from "@hugeicons/core-free-icons";
	import { DropdownMenu } from "bits-ui";
	import Icon from "$lib/components/ui/Icon.svelte";
	import type { Snippet } from "svelte";

	interface Props {
		/** What is being set; the menu's heading */
		label: string;
		/** The current value, on the chip */
		text: string;
		value: string;
		options: QuickSettingOption[];
		/** An option's icon, by its value and size; the chip shows the current one's */
		icon: Snippet<[string, number]>;
		/** Returns true when it opened a dialog, which then keeps the focus */
		onselect: (value: string) => boolean | void;
		/** Where the options themselves are managed */
		manage?: { label: string; onselect: () => void };
		/** For a value too short to cut off when the banner is narrow */
		rigid?: boolean;
		align?: "start" | "end";
	}

	let {
		label,
		text,
		value,
		options,
		icon,
		onselect,
		manage,
		rigid = false,
		align = "start",
	}: Props = $props();

	let opensDialog = false;
</script>

<DropdownMenu.Root>
	<DropdownMenu.Trigger
		class={["group", rigid ? "shrink-0" : "min-w-0", chipClass]}
		aria-label="{label}: {text}"
		title={label}
	>
		<span class="flex size-4 shrink-0 items-center justify-center opacity-80">
			{@render icon(value, 14)}
		</span>
		<span class="max-w-36 truncate">{text}</span>
		<Icon
			icon={ChevronDownIcon}
			size={12}
			class="shrink-0 opacity-50 transition-transform group-data-[state=open]:rotate-180 @max-2xl:hidden"
		/>
	</DropdownMenu.Trigger>
	<DropdownMenu.Portal>
		<DropdownMenu.Content
			data-popover-menu
			class="bg-base-200 border-base-300 rounded-box popover-animate z-50 flex max-h-(--bits-dropdown-menu-content-available-height) w-80 flex-col gap-0.5 overflow-y-auto border p-1.5 shadow-xl outline-none"
			{align}
			sideOffset={6}
			preventScroll={false}
			onCloseAutoFocus={(event) => {
				if (opensDialog) event.preventDefault();
				keepsFocus(event);
				opensDialog = false;
			}}
		>
			<span class="text-base-content/50 px-2 pt-1 pb-1.5 text-xs font-semibold">{label}</span>
			<DropdownMenu.RadioGroup {value}>
				{#each options as option (option.value)}
					<DropdownMenu.RadioItem
						value={option.value}
						disabled={option.disabled}
						class="rounded-field data-highlighted:bg-base-300 flex cursor-pointer items-center gap-2.5 px-2 py-1.5 text-sm outline-none data-disabled:cursor-default data-disabled:opacity-50"
						onSelect={() => (opensDialog = onselect(option.value) === true)}
					>
						{#snippet children({ checked })}
							<span
								class={[
									"flex size-8 shrink-0 items-center justify-center rounded-full",
									checked
										? "bg-primary/15 text-primary"
										: "bg-base-300 text-base-content/60",
								]}
							>
								{@render icon(option.value, 16)}
							</span>
							<span class="flex min-w-0 flex-1 flex-col">
								<span class={["truncate", checked && "font-semibold"]}
									>{option.title}</span
								>
								{#if option.hint}
									<span class="text-base-content/60 text-xs">{option.hint}</span>
								{/if}
							</span>
							{#if checked}
								<Icon icon={CheckIcon} size={14} class="text-primary shrink-0" />
							{/if}
						{/snippet}
					</DropdownMenu.RadioItem>
				{/each}
			</DropdownMenu.RadioGroup>
			{#if manage}
				<DropdownMenu.Separator class="bg-base-content/10 mx-2 my-1 h-px" />
				<DropdownMenu.Item
					class="rounded-field text-base-content/70 data-highlighted:bg-base-300 flex cursor-pointer items-center gap-2.5 px-2 py-1.5 text-xs outline-none"
					onSelect={manage.onselect}
				>
					<span class="flex w-8 shrink-0 justify-center"
						><Icon icon={SettingsIcon} size={14} /></span
					>
					{manage.label}
				</DropdownMenu.Item>
			{/if}
		</DropdownMenu.Content>
	</DropdownMenu.Portal>
</DropdownMenu.Root>
