# Graft website

Vite + React + TypeScript. Design source: the "Graft — Home v2" artboard in Paper.

```sh
npm install
npm run dev      # http://localhost:5173
npm run build    # type-check and build to dist/
npm run figures  # regenerate the blog's Anatomy figures (src/generated/)
npm run og       # re-render public/og.png, the 1200×630 link preview (needs Chrome)
```

Pages: the home page (`src/App.tsx`), `docs.html` (`src/docs/`), `changelog.html` (`src/changelog/`), `benchmarks.html` (`src/benchmarks/`) and the blog.

- `src/docs/content.tsx`: every docs page and section; add a page to `PAGES` and it appears in the sidebar, search and overview grid.
- `src/changelog/main.tsx`: `ENTRIES`, newest first, one per merged PR or group of PRs.
- `src/components/nexvyn/`: NavigationCompass, BounceSidebar and ScrollIndicator from Nexvyn UI, as adapted (no `motion` dependency) in Astrid.
- `src/components/Flora.tsx`: the `public/` illustrations, placed so they peek in from an edge.
- `src/styles.css`: design tokens (`:root`) and all styles; breakpoints at 1100, 900 and 640px.
- `src/components/`: one component per page section.
- `src/components/features/Showcase.tsx`: the home page's **In plain terms** section (`id="plain-terms"`), a tabbed showcase with one SVG scene per tab. It sits where the stepped dither cards used to, and keeps their texture: the turbulence filter in `show-dither` stipples its tinted panel. `features.css` holds the layout, the dither and the scene motion, which only runs while the section is on screen and never under reduced motion.
- `src/components/Features.tsx`: the features section below it (`[01] What a worktree leaves to you`): the radar overlap list, the integrate steps and the Blueprints / Bud & Ring / `graft run` cells. Its `.bento` styles live in `src/styles.css`.
- `src/components/ScrollStatement.tsx`: the pinned scroll statement whose hook inks in word by word; it is the only thing left of the plain-terms cards #169 drew.
- `src/components/AtWork.tsx`: `[02] See Graft at work.`, the vertical-tabs results section (Disk, Create & prune, Shared layers, Radar). Its numbers are quoted from `bench/results` and the run directory each card came from is named under its statement; it is a historical section, so a number that has drifted is reported, not edited.
- Scene vocabulary in `features/scenes.tsx`: `pill` for anything labelled, `leaf` for foliage (stem, tapered blade, midrib, folded lower half), `track`/`fill` for bars, and `growTree` for anything wooded, so all six scenes are drawn by the same hand.
- Benchmark figures live in `src/benchmarks/tables.ts` and nowhere else: the home page's single band (`components/BenchBand.tsx`) reads its three numbers out of `CREATE` through `BAND`, and `/benchmarks` (`src/benchmarks/BenchmarksPage.tsx`) renders all of the tables. Every table names the files under `bench/results` it was measured in, and `scripts/check-benchmarks.mjs` (run by the `ci scripts` job) fails when one of them is renamed or deleted, or when a band figure is not a cell `CREATE` holds. The terminal in `ProductShot.tsx` is illustrative.

## Routes

One app (`index.html`, `src/main.tsx`, routes in `src/routes.tsx`): `/`, `/docs`, `/docs/<page>`, `/benchmarks`, `/changelog`, `/blog` and `/blog/<slug>`. `npm run build` prerenders every route to HTML (`scripts/prerender.mjs`), so pages work with JavaScript off and crawlers, link previews and AI agents get real content; it also writes `llms.txt`, `llms-full.txt`, `blog/<slug>.md`, `sitemap.xml` and `robots.txt`. Fonts are self-hosted (Fontsource), preloaded and cached as immutable assets. The host must rewrite unknown paths to `/index.html`: `vercel.json` does this on Vercel (static files are still served first), and `npm run dev` and `npm run preview` already do.

- `src/blog/posts.ts`: blog posts as blocks (render as HTML, copy as Markdown). Figures are built by `scripts/build-figures.mjs` with the vendored Anatomy kit (`vendor/anatomy/`, MIT).
- `src/docs/brand.tsx`: the brand guidelines page.
- `src/components/art/DitherTree.tsx`: the Bayer-dithered, growing trees.
- `src/components/Icon.tsx`: Hugeicons used across the site.
