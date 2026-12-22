// One Rift OpenID sign-in dialog for the whole app: Settings and a launch that needs
// a ticket both open this one. Tokens and tickets stay in the Electron host.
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
