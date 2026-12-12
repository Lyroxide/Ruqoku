// @ts-check
import { satteri } from '@astrojs/markdown-satteri';
import starlight from '@astrojs/starlight';
import { defineConfig } from 'astro/config';
import { specLinks } from './src/plugins/spec-links.mjs';

// GitHub Pages serves a project site from a folder named after the repository.
const site = 'https://lyroxide.github.io';
const base = '/Ruqoku';
const repo = 'https://github.com/Lyroxide/Ruqoku';

export default defineConfig({
	site,
	base,
	markdown: { processor: satteri({ mdastPlugins: [specLinks({ base })] }) },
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
			sidebar: [
				{
					label: 'Start here',
					translations: { ja: 'はじめに' },
					items: [{ slug: 'install' }, { slug: 'guide' }],
				},
				{
					label: 'Ruqoku 0.1',
					translations: { ja: '鏤刻 0.1' },
					items: [
						{ slug: 'accessibility' },
						{ slug: 'performance' },
						{ label: 'Releases', translations: { ja: 'リリース' }, link: `${repo}/releases` },
						{ label: 'Contributing', translations: { ja: '開発に参加する' }, link: `${repo}/blob/main/CONTRIBUTING.md` },
					],
				},
				{
					label: 'Design',
					translations: { ja: '設計' },
					items: [{ autogenerate: { directory: 'design' } }],
				},
			],
		}),
	],
});
