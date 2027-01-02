<script lang="ts">
	import { goto } from "$app/navigation";

	$effect(() => {
		void goto("/", { replaceState: true });
	});
</script>
