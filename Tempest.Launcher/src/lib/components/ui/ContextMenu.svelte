<script lang="ts" module>
	import type { IconData } from "./Icon.svelte";

	export type ContextMenuItem =
		| {
				type?: "item";
				label: string;
				icon?: IconData;
				onselect: () => void;
				disabled?: boolean;
				danger?: boolean;
		  }
		| {
				type: "separator";
		  };

	// A right-click on another target does not count as leaving the open menu, so the next
	// one to open closes it.
	let closeOpenMenu: (() => void) | undefined;

	export function closeOpenContextMenu(): void {
		closeOpenMenu?.();
		closeOpenMenu = undefined;
	}
</script>

<script lang="ts">
	import { ContextMenu as ContextMenuPrimitive } from "bits-ui";
	import Icon from "./Icon.svelte";
	import type { Snippet } from "svelte";

	interface Props {
		items: ContextMenuItem[];
		label?: string;
		menuClass?: string;
		children: Snippet<[Record<string, unknown>]>;
	}

	let { items, label, menuClass = "w-52", children }: Props = $props();

	let open = $state(false);
	let chosen = false;
	const closeSelf = () => (open = false);

	function setOpen(value: boolean) {
		if (value && !open) {
			closeOpenMenu?.();
			closeOpenMenu = closeSelf;
		} else if (!value && closeOpenMenu === closeSelf) {
			closeOpenMenu = undefined;
		}
		open = value;
	}

	$effect(() => {
		return () => {
			if (closeOpenMenu === closeSelf) {
				closeOpenMenu = undefined;
			}
		};
	});

	const visibleItems = $derived.by(() => {
		const normalized: ContextMenuItem[] = [];
		for (const item of items) {
			if (item.type === "separator") {
				if (normalized.length > 0 && normalized.at(-1)?.type !== "separator") {
					normalized.push(item);
				}
			} else {
				normalized.push(item);
			}
		}
		if (normalized.at(-1)?.type === "separator") {
			normalized.pop();
		}
		return normalized;
	});

	function wrapTriggerProps(props: Record<string, unknown>): Record<string, unknown> {
		const originalOnContextMenu = props.oncontextmenu as
			| ((event: MouseEvent) => void)
			| undefined;
		return {
			...props,
			oncontextmenu: (event: MouseEvent) => {
				if (
					event.target instanceof Element &&
					event.target.closest("input, textarea, [contenteditable='true']")
				) {
					return;
				}
				originalOnContextMenu?.(event);
			},
		};
	}

	function handleCloseAutoFocus(event: Event) {
		if (chosen || document.querySelector("[data-popover-menu][data-state='open']")) {
			event.preventDefault();
		}
		chosen = false;
	}
</script>

{#if visibleItems.length === 0}
	{@render children({})}
{:else}
	<ContextMenuPrimitive.Root bind:open={() => open, setOpen}>
		<ContextMenuPrimitive.Trigger>
			{#snippet child({ props })}
				{@render children(wrapTriggerProps(props))}
			{/snippet}
		</ContextMenuPrimitive.Trigger>
		<ContextMenuPrimitive.Portal>
			<ContextMenuPrimitive.Content
				preventScroll={false}
				data-popover-menu
				aria-label={label}
				onCloseAutoFocus={handleCloseAutoFocus}
				class="bg-base-300 rounded-box border-base-content/10 popover-animate z-50 min-w-[180px] border p-1 shadow-xl outline-none"
			>
				<ul role="none" class="menu {menuClass}">
					{#each visibleItems as item, index (item.type === "separator" ? `sep-${index}` : `${item.label}-${index}`)}
						{#if item.type === "separator"}
							<li
								role="separator"
								class="border-base-content/10 pointer-events-none my-1 border-t"
							></li>
						{:else}
							<ContextMenuPrimitive.Item
								disabled={item.disabled}
								onSelect={() => {
									chosen = true;
									item.onselect();
								}}
							>
								{#snippet child({ props })}
									<li role="none">
										<button
											{...props}
											type="button"
											disabled={item.disabled}
											class={[
												"data-highlighted:bg-base-content/10 cursor-pointer",
												item.danger && "text-error",
											]}
										>
											{#if item.icon}
												<Icon icon={item.icon} size={16} />
											{/if}
											<span class="truncate">{item.label}</span>
										</button>
									</li>
								{/snippet}
							</ContextMenuPrimitive.Item>
						{/if}
					{/each}
				</ul>
			</ContextMenuPrimitive.Content>
		</ContextMenuPrimitive.Portal>
	</ContextMenuPrimitive.Root>
{/if}
