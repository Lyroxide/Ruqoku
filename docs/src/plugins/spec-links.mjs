// Links the design's cross-references across its pages. "§5.2", "ED-48" and
// "Appendix A" in any page's text become links to the design page and heading
// or requirement that defines them, and each requirement's definition
// ("- **ED-48** ...") gets the anchor they point at. Links written as
// "/design/..." get the site's base, which Markdown links don't get by
// themselves.
//
// Astro keeps rendered pages in node_modules/.astro/data-store.json and
// renders only changed pages again. After changing this file, delete that
// folder so that every page goes through it.

import { readdirSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import GithubSlugger from 'github-slugger';

const PREFIXES = 'SH|TR|PN|ED|TY|IM|TA|RB|CV|CD|OL|MD|CL|SN|TG|FM|RS|EX|AS|FN|PF|IN|AR|AC|SP|SR';
const ID = new RegExp(`^(?:${PREFIXES})-\\d+$`);
const DEFINITION = new RegExp(`^\\s*[-*] (?:~~)?\\*\\*((?:${PREFIXES})-\\d+)\\*\\*`);
const REFERENCE = new RegExp(`§(\\d+(?:\\.\\d+)*)|\\b((?:${PREFIXES})-\\d+)\\b|\\b(Appendix [A-D])\\b`, 'g');
const DESIGN = new URL('../content/docs/design/', import.meta.url);

/** Maps "5", "5.2", "ED-48" and "Appendix A" to the URL that defines each. */
function targets(base) {
	const map = new Map();
	for (const file of readdirSync(DESIGN).filter((f) => f.endsWith('.md'))) {
		const name = file.slice(0, -3);
		const page = `${base}/design/${name === 'index' ? '' : `${name}/`}`;
		const slugger = new GithubSlugger();
		let fence = false;
		for (const line of readFileSync(new URL(file, DESIGN), 'utf8').split('\n')) {
			if (line.startsWith('```')) fence = !fence;
			if (fence) continue;
			let m;
			if ((m = line.match(/^title: "(?:(\d+)\.|(Appendix [A-D]))/))) {
				map.set(m[1] ?? m[2], page);
			} else if ((m = line.match(/^#{2,6} (.*)/))) {
				// The same slug as the heading's id: its text without inline code or emphasis marks.
				const heading = m[1].replace(/`|\*\*?/g, '');
				const slug = slugger.slug(heading);
				const number = heading.match(/^(\d+(?:\.\d+)*)\.? /);
				if (number) map.set(number[1], `${page}#${slug}`);
			} else if ((m = line.match(DEFINITION))) {
				map.set(m[1], `${page}#${m[1].toLowerCase()}`);
			}
		}
	}
	return map;
}

/** A Sätteri mdast plugin; `base` is the site's base path, such as "/Ruqoku". */
export function specLinks({ base }) {
	const map = targets(base);
	const missing = new Set();
	return {
		name: 'ruqoku-spec-links',

		strong(node, ctx) {
			const id = ctx.textContent(node);
			if (!ID.test(id) || ctx.indexOf(node) !== 0) return;
			const paragraph = ctx.parent(node);
			if (paragraph?.type !== 'paragraph' || ctx.parent(paragraph)?.type !== 'listItem') return;
			ctx.setProperty(node, 'data', { hProperties: { id: id.toLowerCase() } });
		},

		text(node, ctx) {
			const matches = [...node.value.matchAll(REFERENCE)];
			if (!matches.length) return;
			for (let p = ctx.parent(node); p; p = ctx.parent(p)) {
				if (p.type === 'link' || p.type === 'heading') return;
				if (p.type === 'strong' && ID.test(node.value)) return;
			}
			const parts = [];
			let last = 0;
			for (const m of matches) {
				const url = map.get(m[1] ?? m[2] ?? m[3]);
				if (!url) {
					const where = ctx.fileURL ? fileURLToPath(ctx.fileURL) : 'a page';
					if (!missing.has(m[0] + where)) console.warn(`[spec-links] ${where}: nothing in the design defines ${m[0]}`);
					missing.add(m[0] + where);
					continue;
				}
				if (m.index > last) parts.push({ type: 'text', value: node.value.slice(last, m.index) });
				parts.push({ type: 'link', url, children: [{ type: 'text', value: m[0] }] });
				last = m.index + m[0].length;
			}
			if (!parts.length) return;
			if (last < node.value.length) parts.push({ type: 'text', value: node.value.slice(last) });
			ctx.replaceNode(node, parts);
		},

		link(node, ctx) {
			const url = node.url;
			if (url.startsWith('/') && !url.startsWith('//') && !url.startsWith(`${base}/`)) {
				ctx.setProperty(node, 'url', base + url);
			}
		},
	};
}
