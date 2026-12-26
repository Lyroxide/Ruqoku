// @ts-check
import { satteri } from '@astrojs/markdown-satteri';
import starlight from '@astrojs/starlight';
import { defineConfig } from 'astro/config';

// GitHub Pages serves a project site from a folder named after the repository.
const site = 'https://lyroxide.github.io';
const base = '/Ruqoku';
const repo = 'https://github.com/Lyroxide/Ruqoku';

export default defineConfig({
	site,
	base,
	markdown: { processor: satteri() },
	integrations: [
		starlight({
			title: { en: 'Ruqoku', ja: '鏤刻' },
			description: 'A desktop editor for writing Japanese stories.',
			logo: { src: './src/assets/icon.svg' },
			social: [{ icon: 'github', label: 'GitHub', href: repo }],
			editLink: { baseUrl: `${repo}/edit/main/docs/` },
			customCss: ['./src/styles/custom.css'],
			defaultLocale: 'root',
			locales: {
				root: { label: 'English', lang: 'en' },
				ja: { label: '日本語', lang: 'ja' },
			},
			// The app's F1 help shows the same pages in this order, less install (crates/ruqoku-ui/src/guide.rs).
			sidebar: [
				{
					label: 'Start here',
					translations: { ja: 'はじめに' },
					items: ['install', 'getting-started'],
				},
				{
					label: 'Write',
					translations: { ja: '書く' },
					items: ['writing', 'project-tree', 'views', 'panes', 'focus-mode'],
				},
				{
					label: 'Plan',
					translations: { ja: '構想する' },
					items: ['planning', 'research', 'names', 'targets'],
				},
				{
					label: 'Revise',
					translations: { ja: '推敲する' },
					items: ['snapshots', 'search', 'proofreading'],
				},
				{
					label: 'Share',
					translations: { ja: '取り込みと書き出し' },
					items: ['import', 'export'],
				},
				{
					label: 'Your work',
					translations: { ja: '作品の保管' },
					items: ['saving', 'project-files', 'privacy'],
				},
				{
					label: 'Customize',
					translations: { ja: 'カスタマイズ' },
					items: ['settings', 'fonts', 'shortcuts', 'accessibility'],
				},
				{
					label: 'Help',
					translations: { ja: 'ヘルプ' },
					items: [
						'troubleshooting',
						{ label: 'Releases', translations: { ja: 'リリース' }, link: `${repo}/releases` },
						{ label: 'Contributing', translations: { ja: '開発に参加する' }, link: `${repo}/blob/main/CONTRIBUTING.md` },
					],
				},
			],
		}),
	],
});
