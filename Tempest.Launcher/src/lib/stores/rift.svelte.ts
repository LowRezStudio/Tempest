// One Rift OpenID sign-in dialog for the whole app: Settings and a launch that needs
// a ticket both open this one. Tokens and tickets stay in the Electron host.
import { m } from "$lib/paraglide/messages";
import { addToast } from "$lib/stores/ui.svelte";
import type { RiftBan } from "$ipc/contract";
import type { LoginServer } from "$lib/types/login-server";

export const riftLogin = $state<{
	open: boolean;
	server: LoginServer | null;
	note?: string;
}>({
	open: false,
	server: null,
});

/**
 * Opens the Rift sign-in dialog for the given login server.
 * @param server - The saved login server to authenticate against.
 * @param note - Optional reason why sign-in is needed.
 */
export const openRiftLogin = (server: LoginServer, note?: string) => {
	riftLogin.server = server;
	riftLogin.note = note;
	riftLogin.open = true;
};

const banDuration = ({ expiresAt }: RiftBan): string => {
	if (expiresAt === null) return m.rift_banned_permanent();
	const minutes = Math.max(1, Math.ceil((expiresAt - Date.now()) / 60_000));
	return m.rift_banned_until({
		date: new Date(expiresAt).toLocaleString([], { dateStyle: "medium", timeStyle: "short" }),
		hours: Math.floor(minutes / 60),
		minutes: minutes % 60,
	});
};

/**
 * Tells the player that the server refuses their account. Stays until dismissed.
 * @param server - The login server that refused the account.
 * @param ban - The reason and the end of the ban.
 */
export const showRiftBan = (server: LoginServer, ban: RiftBan) => {
	const reason = ban.reason ? ` ${m.rift_banned_reason({ reason: ban.reason })}` : "";
	addToast({
		title: m.rift_banned_title({ name: server.name }),
		message: `${banDuration(ban)}${reason}`,
		tone: "error",
		duration: 0,
	});
};
