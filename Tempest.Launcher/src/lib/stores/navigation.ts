import { goto } from "$app/navigation";

type NavigationLike = {
	type: string;
	delta?: number | null;
	from: { url: URL } | null;
	to: { url: URL } | null;
};

let historyDepth = 0;

export function recordNavigation(navigation: NavigationLike): void {
	if (navigation.type === "enter") {
		historyDepth = 0;
		return;
	}
	if (navigation.type === "popstate") {
		historyDepth = Math.max(0, historyDepth + (navigation.delta ?? -1));
		return;
	}
	if (navigation.from?.url.href !== navigation.to?.url.href) {
		historyDepth += 1;
	}
}

export function goBack(fallback = "/"): void {
	if (typeof window !== "undefined" && historyDepth > 0) {
		window.history.back();
		return;
	}
	void goto(fallback);
}
