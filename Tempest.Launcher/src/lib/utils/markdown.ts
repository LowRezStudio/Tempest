import DOMPurify from "dompurify";
import hljs from "highlight.js/lib/common";
import { Marked } from "marked";

const SAFE_LINK_SCHEME = /^(?:https?:|mailto:)/i;
const SAFE_IMAGE_SCHEME = /^https?:/i;
const ALLOWED_CODE_CLASS = /^(?:hljs(?:-[a-z0-9-]+)?|language-[a-z0-9_+-]+|[a-z]+_)$/;

function escapeHtml(text: string): string {
	return text
		.replaceAll("&", "&amp;")
		.replaceAll("<", "&lt;")
		.replaceAll(">", "&gt;")
		.replaceAll('"', "&quot;")
		.replaceAll("'", "&#39;");
}

function isSafeUrl(raw: string, scheme: RegExp): boolean {
	const value = raw.trim();
	if (!value) return false;
	try {
		const parsed = new URL(value);
		return scheme.test(parsed.protocol);
	} catch {
		return false;
	}
}

const markdown = new Marked({
	gfm: true,
	breaks: false,
	renderer: {
		code({ text, lang }) {
			const language = lang?.trim().split(/\s+/)[0]?.toLowerCase() ?? "";
			if (language && hljs.getLanguage(language)) {
				const highlighted = hljs.highlight(text, {
					language,
					ignoreIllegals: true,
				}).value;
				return `<pre><code class="hljs language-${escapeHtml(language)}">${highlighted}</code></pre>\n`;
			}
			return `<pre><code class="hljs">${escapeHtml(text)}</code></pre>\n`;
		},
	},
});

// Mod READMEs and release notes come from untrusted sources and marked keeps raw HTML,
// so sanitize the final HTML before {@html} renders it.
const purifier = DOMPurify();

purifier.addHook("afterSanitizeAttributes", (node) => {
	const tag = node.tagName;

	// Restrict `class` strictly to highlight.js tokens on code/span so untrusted HTML
	// cannot spoof UI or overlay the launcher with global Tailwind/daisyUI classes.
	if (node.hasAttribute("class")) {
		if (tag === "CODE" || tag === "SPAN") {
			const kept = (node.getAttribute("class") ?? "")
				.split(/\s+/)
				.filter((token) => ALLOWED_CODE_CLASS.test(token));
			if (kept.length > 0) {
				node.setAttribute("class", kept.join(" "));
			} else {
				node.removeAttribute("class");
			}
		} else {
			node.removeAttribute("class");
		}
	}

	if (tag === "A") {
		// Links open through openUrl() on purpose; never let them target a new window.
		node.removeAttribute("target");
		node.setAttribute("rel", "noopener noreferrer");
		const href = node.getAttribute("href");
		if (href !== null && !href.trim().startsWith("#") && !isSafeUrl(href, SAFE_LINK_SCHEME)) {
			node.removeAttribute("href");
		}
	}

	if (tag === "IMG") {
		const src = node.getAttribute("src");
		if (src === null || !isSafeUrl(src, SAFE_IMAGE_SCHEME)) {
			node.removeAttribute("src");
		}
		node.setAttribute("loading", "lazy");
		node.setAttribute("referrerpolicy", "no-referrer");
	}
});

export function renderUntrustedMarkdown(source: string): string {
	const html = markdown.parse(source, { async: false }) as string;
	return purifier.sanitize(html, {
		USE_PROFILES: { html: true },
		FORBID_TAGS: [
			"style",
			"iframe",
			"frame",
			"frameset",
			"object",
			"embed",
			"applet",
			"form",
			"input",
			"button",
			"textarea",
			"select",
			"base",
			"meta",
			"link",
			"dialog",
			"noscript",
			"template",
		],
		FORBID_ATTR: [
			"style",
			"srcset",
			"formaction",
			"action",
			"id",
			"name",
			"autofocus",
			"tabindex",
			"contenteditable",
			"draggable",
			"popover",
			"popovertarget",
			"popovertargetaction",
			"command",
			"commandfor",
		],
	});
}
