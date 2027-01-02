<script lang="ts">
	import { page } from "$app/state";
	import { gamepadState } from "$lib/input/gamepad.svelte";
	import { m } from "$lib/paraglide/messages";

	const glyphs = $derived.by(() => {
		if (gamepadState.family === "playstation") {
			return { a: "×", b: "○", x: "□", y: "△", lb: "L1", rb: "R1" };
		}
		if (gamepadState.family === "nintendo") {
			return { a: "B", b: "A", x: "Y", y: "X", lb: "L", rb: "R" };
		}
		return { a: "A", b: "B", x: "X", y: "Y", lb: "LB", rb: "RB" };
	});

	const onMain = $derived(page.url.pathname === "/");
	const onInstance = $derived(page.url.pathname.startsWith("/instance/"));
</script>

{#if gamepadState.active}
	<footer
		class="bg-base-300 border-base-content/10 text-base-content/75 flex h-8 shrink-0 items-center justify-center gap-4 border-t px-4 text-xs"
		aria-hidden="true"
	>
		<span class="flex items-center gap-1.5">
			<kbd class="kbd kbd-xs">{glyphs.a}</kbd>
			<span>{m.controller_select()}</span>
		</span>
		<span class="flex items-center gap-1.5">
			<kbd class="kbd kbd-xs">{glyphs.b}</kbd>
			<span>{m.controller_back()}</span>
		</span>
		{#if onMain || onInstance}
			<span class="flex items-center gap-1.5">
				<kbd class="kbd kbd-xs">{glyphs.x}</kbd>
				<span>{m.controller_play()}</span>
			</span>
		{/if}
		{#if onMain}
			<span class="flex items-center gap-1.5">
				<kbd class="kbd kbd-xs">{glyphs.y}</kbd>
				<span>{m.controller_new_instance()}</span>
			</span>
		{/if}
		<span class="flex items-center gap-1.5">
			<kbd class="kbd kbd-xs">{glyphs.lb}</kbd>
			<kbd class="kbd kbd-xs">{glyphs.rb}</kbd>
			<span>{m.controller_switch_tab()}</span>
		</span>
	</footer>
{/if}
