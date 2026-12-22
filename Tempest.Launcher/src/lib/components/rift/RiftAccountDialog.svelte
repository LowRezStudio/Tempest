<script lang="ts">
	import { Check, Copy, ExternalLink, KeyRound } from "@lucide/svelte";
	import { useQueryClient } from "@tanstack/svelte-query";
	import Modal from "$lib/components/ui/Modal.svelte";
	import { m } from "$lib/paraglide/messages";
	import { openUrl } from "$lib/platform/api";
	import {
		cancelRiftLogin,
		completeRiftLogin,
		createRiftPasswordLoginMutation,
		startRiftLogin,
	} from "$lib/queries/rift";
	import { addToast } from "$lib/stores/ui.svelte";
	import type { RiftLoginStartResult } from "$ipc/contract";
	import type { LoginServer } from "$lib/types/login-server";

	interface Props {
		open: boolean;
		server: LoginServer | null;
		note?: string;
	}

	let { open = $bindable(false), server, note }: Props = $props();

	const queryClient = useQueryClient();
	const passwordLogin = createRiftPasswordLoginMutation();

	let starting = $state(false);
	let loginState = $state<RiftLoginStartResult | null>(null);
	let error = $state("");
	let copied = $state(false);
	let username = $state("");
	let password = $state("");
	let activeSessionId: string | null = null;
	let runGeneration = 0;

	const description = $derived.by(() => {
		if (note) return note;
		if (!loginState) return m.rift_login_starting();
		if (loginState.flow === "device_code") return m.rift_login_device_description();
		if (loginState.flow === "authorization_code") return m.rift_login_browser_description();
		return m.rift_login_password_description({ name: server?.name ?? "" });
	});

	function invalidateAccounts(serverUrl: string) {
		void queryClient.invalidateQueries({ queryKey: ["rift", "accounts", serverUrl] });
	}

	async function cancelActiveSession() {
		const sessionId = activeSessionId;
		activeSessionId = null;
		if (sessionId) {
			await cancelRiftLogin(sessionId).catch(() => {});
		}
	}

	async function beginLogin() {
		if (!server) return;
		const target = server;
		const generation = ++runGeneration;
		await cancelActiveSession();

		starting = true;
		loginState = null;
		error = "";
		copied = false;

		try {
			const started = await startRiftLogin(target.baseUrl);
			if (generation !== runGeneration || !open) {
				if (started.flow !== "password") {
					void cancelRiftLogin(started.sessionId).catch(() => {});
				}
				return;
			}
			loginState = started;
			starting = false;

			if (started.flow === "password") return;

			activeSessionId = started.sessionId;
			if (started.flow === "authorization_code") {
				void openUrl(started.authorizationUrl);
			}

			const account = await completeRiftLogin(started.sessionId);
			if (generation !== runGeneration) return;
			activeSessionId = null;
			invalidateAccounts(target.baseUrl);
			open = false;
			addToast({
				message: m.rift_login_success({ server: target.name, name: account.displayName }),
				tone: "success",
			});
		} catch (error_) {
			if (generation !== runGeneration) return;
			activeSessionId = null;
			starting = false;
			error = error_ instanceof Error ? error_.message : String(error_);
		}
	}

	function submitPassword() {
		if (!server || passwordLogin.isPending || !username.trim() || !password) return;
		const target = server;
		error = "";
		passwordLogin.mutate(
			{ serverUrl: target.baseUrl, username: username.trim(), password },
			{
				onSuccess: (account) => {
					open = false;
					addToast({
						message: m.rift_login_success({
							server: target.name,
							name: account.displayName,
						}),
						tone: "success",
					});
				},
				onError: (cause) => {
					error = cause instanceof Error ? cause.message : String(cause);
				},
			},
		);
	}

	async function copyCode(code: string) {
		try {
			await navigator.clipboard.writeText(code);
			copied = true;
			setTimeout(() => (copied = false), 2000);
		} catch {
			/* ignore clipboard errors */
		}
	}

	$effect(() => {
		if (open && server) {
			void beginLogin();
		} else {
			runGeneration++;
			void cancelActiveSession();
			starting = false;
			loginState = null;
			error = "";
			copied = false;
			username = "";
			password = "";
			passwordLogin.reset();
		}
	});
</script>

<Modal
	bind:open
	title={m.rift_login_title({ name: server?.name ?? "Rift" })}
	icon={KeyRound}
	{description}
	class="max-w-md"
	onsubmit={loginState?.flow === "password" ? submitPassword : undefined}
>
	<div class="flex flex-col gap-3">
		{#if starting}
			<div class="flex items-center gap-2 py-2 text-sm">
				<span class="loading loading-spinner loading-sm"></span>
				<span>{m.rift_login_starting()}</span>
			</div>
		{:else if loginState?.flow === "device_code"}
			{@const device = loginState}
			<div class="flex flex-col gap-2">
				<span class="text-base-content/60 text-xs">{m.rift_login_device_code_label()}</span>
				<div class="bg-base-200 rounded-field flex items-center gap-2 px-3 py-2">
					<code class="flex-1 font-mono text-lg font-semibold tracking-widest select-all">
						{device.userCode}
					</code>
					<button
						type="button"
						class="btn btn-ghost btn-xs shrink-0"
						onclick={() => copyCode(device.userCode)}
					>
						{#if copied}
							<Check size={12} />
							{m.rift_login_device_copied()}
						{:else}
							<Copy size={12} />
							{m.rift_login_device_copy_code()}
						{/if}
					</button>
				</div>
				<button
					type="button"
					class="btn btn-primary btn-sm self-start"
					onclick={() =>
						openUrl(device.verificationUriComplete ?? device.verificationUri)}
				>
					<ExternalLink size={14} />
					{m.rift_login_device_open_page()}
				</button>
				{#if !error}
					<p class="text-base-content/60 flex items-center gap-2 text-xs">
						<span class="loading loading-spinner loading-xs"></span>
						{m.rift_login_device_waiting()}
					</p>
				{/if}
			</div>
		{:else if loginState?.flow === "authorization_code"}
			{@const authCode = loginState}
			<div class="flex flex-col gap-2">
				<button
					type="button"
					class="btn btn-sm self-start"
					onclick={() => openUrl(authCode.authorizationUrl)}
				>
					<ExternalLink size={14} />
					{m.rift_login_browser_open_page()}
				</button>
				{#if !error}
					<p class="text-base-content/60 flex items-center gap-2 text-xs">
						<span class="loading loading-spinner loading-xs"></span>
						{m.rift_login_browser_waiting()}
					</p>
				{/if}
			</div>
		{:else if loginState?.flow === "password"}
			<label class="flex flex-col gap-1">
				<span class="text-base-content/60 text-xs">{m.rift_login_username()}</span>
				<input
					type="text"
					class="input input-sm w-full"
					autocomplete="username"
					spellcheck="false"
					required
					bind:value={username}
				/>
			</label>
			<label class="flex flex-col gap-1">
				<span class="text-base-content/60 text-xs">{m.rift_login_password()}</span>
				<input
					type="password"
					class="input input-sm w-full"
					autocomplete="current-password"
					required
					bind:value={password}
				/>
			</label>
		{/if}

		{#if error}
			<p role="alert" class="text-error text-xs break-words">{error}</p>
		{/if}
	</div>

	{#snippet actions()}
		<button type="button" class="btn btn-ghost" onclick={() => (open = false)}>
			{m.common_cancel()}
		</button>
		{#if loginState?.flow === "password"}
			<button
				type="submit"
				class="btn btn-primary"
				disabled={passwordLogin.isPending || !username.trim() || !password}
			>
				{#if passwordLogin.isPending}
					<span class="loading loading-spinner loading-xs"></span>
				{/if}
				{passwordLogin.isPending ? m.common_signing_in() : m.rift_login_submit()}
			</button>
		{:else if error}
			<button type="button" class="btn btn-primary" onclick={() => void beginLogin()}>
				{m.rift_login_retry()}
			</button>
		{/if}
	{/snippet}
</Modal>
