import type { ReactNode } from "react";

/**
 * The six illustrations in the features showcase: one literal scene per tab,
 * drawn as SVG in the site's palette. Nothing here loads at runtime; the markup
 * ships in the prerendered HTML and the motion is CSS.
 *
 * All scenes share one 520 × 400 canvas, drawn with `meet` so they letterbox
 * instead of clipping at any panel aspect ratio, and the lower-left corner is
 * kept clear for the floating card the panel lays over it.
 *
 * Every small object is drawn from the same vocabulary, so the six read as one
 * hand: `pill` for anything labelled (one radius, one stroke, one type size),
 * `leaf` for foliage (a stem, a tapered blade, a midrib and a folded lower
 * half), and `track`/`fill` for any bar (one height, one cap, one colour ramp).
 *
 * Motion lives in features.css and only runs while the section is on screen,
 * never under `prefers-reduced-motion: reduce`. Every scene is drawn complete in
 * its static state, which is also what the prerendered HTML holds.
 */

export type SceneKind = "root" | "delta" | "layers" | "radar" | "landing" | "confinement";

const LABELS: Record<SceneKind, string> = {
  root: "One Root: a trunk with volume standing on two layers of roots, branching into a chip for each graft, with the leaves that graft changed lit up on its branch.",
  delta: "A graft's delta laid over Root: the same file path in Root's card and, on top, the three paths the graft changed, reached by a travelling highlight, above the two cost bars.",
  layers: "A trunk built from stacked package planks fed by a layer cache crate, branching into three grafts.",
  radar: "Two grafts' edits sweeping along arcs toward the one file they both touch, crossing at a marked point above it.",
  landing: "A graft's branch curving down into the history line and joining it at a new commit.",
  confinement: "A write from outside a graft stopped at its fence: the arrow ends at the boundary and the refusal sits where it stops.",
};

/** A labelled pill: one radius, one stroke weight, one type size, in every scene. */
function pill(x: number, y: number, w: number, text: string, tone: "light" | "green" = "light") {
  return (
    <g key={`pill-${text}`}>
      <rect className={tone === "green" ? "s-pill is-green" : "s-pill"} x={x - w / 2} y={y - 14} width={w} height={28} rx={9} />
      <text className="s-text" x={x} y={y + 4} textAnchor="middle">
        {text}
      </text>
    </g>
  );
}

/** A graft's name on a pill, sitting at the end of its branch. */
function graft(x: number, y: number, name: string) {
  return pill(x, y, 84, name);
}

/**
 * A leaf with its stem at (x, y), its blade `len` long along `angle`: a tapered
 * silhouette, a folded lower half and a midrib, so it reads as a leaf rather
 * than a lozenge. `hl` is a leaf that graft changed.
 */
function leaf(x: number, y: number, angle: number, len = 22) {
  const w = len * 0.34;
  return (
    <g key={`leaf-${x}-${y}-${angle}`} transform={`translate(${x} ${y}) rotate(${angle})`}>
      <path className="s-leaf-stem" d={`M${-len * 0.18} 0H1`} />
      <path className="s-leaf-blade" d={`M0 0Q${len * 0.42} ${-w} ${len} 0Q${len * 0.42} ${w} 0 0Z`} />
      <path className="s-leaf-fold" d={`M0 0Q${len * 0.42} ${w} ${len} 0Z`} />
      <path className="s-leaf-rib" d={`M2 0Q${len * 0.5} ${-w * 0.2} ${len - 3} 0`} />
    </g>
  );
}

/** Three leaves on one stem, the crown's mark: same size, same spread, everywhere. */
function fan(x: number, y: number, angle: number, len = 17, spread = 36) {
  return (
    <g key={`fan-${x}-${y}`}>
      {[-1.5, -0.5, 0.5, 1.5].map((k) => leaf(x + Math.cos((angle + k * spread) * Math.PI / 180) * 3, y + Math.sin((angle + k * spread) * Math.PI / 180) * 3, angle + k * spread, len))}
    </g>
  );
}

/** A leaf that graft changed: the highlighted leaf, with a dot at its stem. */
function changed(x: number, y: number, angle: number, len = 22) {
  return (
    <g key={`changed-${x}-${y}`}>
      <g className="is-hl">{leaf(x, y, angle, len)}</g>
      <circle className="s-leaf-dot" cx={x} cy={y} r={2.6} />
    </g>
  );
}

/** A small caption in the scene, sized to the 520-unit canvas. */
function note(x: number, y: number, text: string, anchor: "start" | "middle" | "end" = "start") {
  return (
    <text className="s-note" x={x} y={y} textAnchor={anchor}>
      {text}
    </text>
  );
}

/**
 * A bar in the cost pairs: a track of `w`, filled `share` of the way. Both bars
 * of a pair share this height and these caps, so the lengths are the only thing
 * that differs.
 */
function track(x: number, y: number, w: number, share: number, tone: "worktree" | "graft") {
  return (
    <g key={`track-${y}`}>
      <rect className="s-track" x={x} y={y} width={w} height={9} rx={4.5} />
      <rect className={`s-fill${tone === "graft" ? " is-graft" : ""}`} x={x} y={y} width={Math.max(9, w * share)} height={9} rx={4.5} />
    </g>
  );
}

/**
 * A tree grown the way the site's illustrations grow them: from one trunk, each
 * segment forking into two or three, tapering as it splits. Deterministic, so the
 * prerendered markup and the client agree, and every segment is a filled quad
 * rather than a stroke, so the trunk has volume.
 */
type Segment = { d: string; tip: [number, number]; angle: number; depth: number };

function rng(seed: number) {
  let x = seed >>> 0 || 1;
  return () => {
    x ^= x << 13;
    x ^= x >>> 17;
    x ^= x << 5;
    return ((x >>> 0) % 100000) / 100000;
  };
}

function growTree(x: number, y: number, len: number, width: number, seed: number, depth = 4) {
  const rand = rng(seed);
  const segs: Segment[] = [];
  const walk = (px: number, py: number, angle: number, length: number, w: number, level: number) => {
    const nx = px + Math.cos(angle) * length;
    const ny = py + Math.sin(angle) * length;
    const w2 = w * 0.66;
    const ox = Math.cos(angle + Math.PI / 2);
    const oy = Math.sin(angle + Math.PI / 2);
    segs.push({
      d: `M${px + (ox * w) / 2} ${py + (oy * w) / 2}L${nx + (ox * w2) / 2} ${ny + (oy * w2) / 2}L${nx - (ox * w2) / 2} ${ny - (oy * w2) / 2}L${px - (ox * w) / 2} ${py - (oy * w) / 2}Z`,
      tip: [nx, ny],
      angle,
      depth: level,
    });
    if (level >= depth) return;
    const n = level === 0 ? 3 : 2;
    for (let i = 0; i < n; i++) {
      const spread = 0.62 + rand() * 0.22;
      const a = angle + (i - (n - 1) / 2) * spread + (rand() - 0.5) * 0.26;
      walk(nx, ny, a, length * (0.72 + rand() * 0.1), w2, level + 1);
    }
  };
  walk(x, y, -Math.PI / 2, len, width, 0);
  return segs;
}

const ROOT_TREE = growTree(286, 297, 78, 22, 20261222);
const ROOT_ARMS = [202, 367, 299].map((x) => ROOT_TREE.filter((s) => s.depth === 2).reduce((best, s) => (Math.abs(s.tip[0] - x) < Math.abs(best.tip[0] - x) ? s : best)));
const SAPLING = growTree(408, 296, 38, 7, 771, 3);
const SAPLING_TIPS = SAPLING.filter((s) => s.depth >= 3);

const SCENES: Record<SceneKind, ReactNode> = {
  // Root: a trunk with volume, two layers of roots, and a graft on each limb of the crown.
  root: (
    <>
      <path className="s-ground" d="M60 300H460" />
      <g className="s-hair-lines">
        <path d="M74 300V307M130 300V305M404 300V305M448 300V307" />
      </g>
      <ellipse className="s-contact" cx={286} cy={302} rx={56} ry={6} />

      {/* roots: a farther, paler layer first, the near layer resting on it */}
      <g className="s-root-back">
        <path d="M282 300C278 332 252 350 226 374" />
        <path d="M290 300C296 334 322 352 348 372" />
        <path d="M286 300C286 340 282 364 276 386" />
        <path d="M286 304C296 324 310 336 322 344" />
        <path d="M284 304C274 322 262 332 248 338" />
      </g>
      <g className="s-roots">
        <path d="M282 300C278 326 258 342 234 358" />
        <path d="M290 300C295 328 314 342 334 356" />
        <path d="M286 300C286 332 284 350 278 368" />
        <path d="M286 312C294 328 304 338 314 344" className="is-hair" />
        <path d="M286 312C276 328 266 336 254 340" className="is-hair" />
      </g>

      {/* the crown: trunk and forks, one filled quad per segment */}
      {ROOT_TREE.map((seg) => (
        <path key={seg.d} className="s-wood" d={seg.d} />
      ))}
      <path className="s-wood-hi" d="M281 292C280 266 282 240 284 214" />

      {/* what Root feeds up into every limb */}
      <path className="s-sap-path" d="M286 290C285 262 286 236 288 210C289 186 290 168 291 150" />

      <g className="s-crown">
        {ROOT_TREE.filter((seg) => seg.depth >= 3).map((seg) => fan(seg.tip[0], seg.tip[1], (seg.angle * 180) / Math.PI, 16))}
      </g>

      {/* the leaves each graft changed, out on the limb its pill names */}
      {ROOT_ARMS.map((seg) => (
        <g key={`changed-${seg.tip[0]}`}>{changed(seg.tip[0], seg.tip[1], (seg.angle * 180) / Math.PI, 22)}</g>
      ))}

      {graft(94, 180, "auth")}
      <path className="s-leader" d="M132 182C152 180 176 172 196 160" />
      {graft(464, 180, "billing")}
      <path className="s-leader" d="M426 182C406 180 386 170 372 158" />
      {graft(300, 26, "search")}
      <path className="s-leader" d="M300 40V56" />

      {pill(102, 250, 84, "Root")}
      <path className="s-leader" d="M148 248C186 250 234 258 268 272" />
    </>
  ),

  // The delta: the same file paths in Root's card and, on top, the three the graft changed.
  delta: (
    <>
      {/* the cost pair, on the same edges as the graft card it belongs to */}
      {note(292, 52, "disk per agent")}
      {note(292, 70, "a worktree", "start")}
      {track(292, 78, 180, 1, "worktree")}
      {note(292, 108, "this graft's delta")}
      {track(292, 116, 180, 0.12, "graft")}

      {/* Root: the whole repo, unchanged files grey */}
      <rect className="s-panel" x={40} y={56} width={212} height={244} rx={12} />
      {note(58, 82, "Root · whole repo")}
      {[
        ["src/session.rs", 116],
        ["src/routes.ts", 148],
        ["src/db.rs", 180],
        ["web/app.tsx", 212],
        ["package.json", 244],
      ].map(([name, y]) => (
        <g key={String(name)}>
          <circle className="s-dot is-quiet" cx={62} cy={Number(y) - 3} r={2.4} />
          {note(74, Number(y), String(name))}
          <path className="s-rowline" d={`M58 ${Number(y) + 9}H234`} />
        </g>
      ))}

      {/* the graft's delta, solid, laid over the same paths */}
      <rect className="s-panel" x={292} y={150} width={180} height={150} rx={12} />
      {note(310, 176, "graft auth · delta")}
      <rect className="s-solid" x={310} y={186} width={144} height={24} rx={6} />
      {note(320, 203, "src/session.rs")}
      <rect className="s-solid" x={310} y={216} width={144} height={24} rx={6} />
      {note(320, 233, "src/routes.ts")}
      {note(310, 264, "+1 more path")}
      {note(310, 286, "everything else is Root's")}

      {/* Root feeding the paths the graft changed */}
      <path className="s-sap-path" d="M252 120C276 126 280 166 292 192" />
      <circle className="s-mark" cx={294} cy={194} r={15} />
    </>
  ),

  // Layers: a trunk of built packages that every graft branches from.
  layers: (
    <>
      <path className="s-ground" d="M214 300H480" />
      <g className="s-crate">
        <rect x={40} y={148} width={112} height={88} rx={9} />
        <rect x={60} y={168} width={72} height={16} rx={3} />
        <rect x={60} y={190} width={72} height={16} rx={3} />
      </g>
      {note(96, 262, "layer cache", "middle")}
      <path className="s-feed" d="M158 192H238" />
      <g className="s-stack">
        {[272, 244, 216, 188, 160, 132].map((y) => (
          <rect key={y} className="s-plank" x={246} y={y} width={58} height={28} />
        ))}
        <rect className="s-scan" x={246} y={272} width={58} height={28} />
      </g>
      {note(318, 272, "node_modules")}
      <g className="s-branches">
        <path d="M275 132C272 108 236 94 200 88" />
        <path d="M275 132V60" />
        <path d="M275 132C278 108 314 94 350 88" />
      </g>
      {graft(200, 84, "auth")}
      {graft(275, 58, "api")}
      {graft(350, 84, "search")}
    </>
  ),

  // Radar: two grafts' edits sweeping the one file they both touch, crossing above it.
  radar: (
    <>
      <path className="s-ground" d="M64 316H456" />
      <g className="s-hair-lines">
        <path d="M104 316V322M260 316V322M416 316V322" />
      </g>

      {/* the two sweeps: mirrored about the file, so they cross on its axis */}
      <path className="s-arc" d="M112 250C118 150 190 96 284 178" />
      <path className="s-arc" d="M408 250C402 150 330 96 236 178" />
      <path className="s-feed is-a" d="M112 250C118 150 190 96 284 178" />
      <path className="s-feed is-b" d="M408 250C402 150 330 96 236 178" />
      <polygon className="s-arrow" points="293.1,184.1 279.3,181.5 285.4,172.3" />
      <polygon className="s-arrow" points="226.9,184.1 234.6,172.3 240.7,181.5" />

      {/* the crossing, marked where the two edits meet, and the verdict it raises */}
      <circle className="s-halo" cx={260} cy={160} r={16} />
      <rect className="s-cross" x={254} y={154} width={12} height={12} rx={2} transform="rotate(45 260 160)" />
      <rect className="s-panel" x={172} y={66} width={176} height={48} rx={10} />
      {note(260, 86, "same symbol", "middle")}
      {note(260, 103, "auth × billing", "middle")}
      <path className="s-leader" d="M260 116V146" />

      {/* the file both agents are editing, held in Root */}
      <rect className="s-panel" x={196} y={182} width={128} height={64} rx={10} />
      {note(260, 206, "src/session.rs", "middle")}
      {note(260, 226, "fn refresh_token", "middle")}
      {note(260, 264, "in Root", "middle")}

      {pill(108, 274, 84, "auth")}
      {pill(412, 274, 84, "billing")}
      {note(108, 300, "3 edits", "middle")}
      {note(412, 300, "1 edit", "middle")}
    </>
  ),

  // Landing: the branch comes down and joins history at one ordinary commit.
  landing: (
    <>
      {note(44, 292, "main")}
      <path className="s-history" d="M44 300H470" />
      {[110, 196, 282, 430].map((x) => (
        <circle key={x} className="s-commit" cx={x} cy={300} r={6} />
      ))}
      <circle className="s-commit is-new" cx={356} cy={300} r={9} />
      <circle className="s-halo" cx={356} cy={300} r={19} />
      <path className="s-land-path" d="M160 92C330 96 416 170 356 300" />
      <path className="s-land-comet" d="M160 92C330 96 416 170 356 300" />
      {graft(160, 84, "auth")}
      <g className="s-steps">
        <circle className="s-step-dot" cx={262} cy={108} r={4.5} />
        {note(262, 92, "rebase", "middle")}
        <circle className="s-step-dot" cx={344} cy={150} r={4.5} />
        {note(372, 148, "merge")}
        <circle className="s-step-dot" cx={382} cy={222} r={4.5} />
        {note(404, 226, "test")}
      </g>
      {note(356, 336, "one plain git commit", "middle")}
    </>
  ),

  // Confinement: a write from outside stopped at the fence around its graft.
  confinement: (
    <>
      {/* the graft's ground and the lighter field the fence encloses */}
      <path className="s-ground" d="M60 300H460" />
      <g className="s-hair-lines">
        <path d="M78 300V307M140 300V305M300 300V305M440 300V307" />
      </g>
      <rect className="s-field" x={182} y={78} width={290} height={222} rx={20} />
      <rect className="s-fence" x={182} y={78} width={290} height={222} rx={20} />

      {/* the fence: three pickets and two rails, standing on the graft's edge, with its shadow */}
      <rect className="s-wall-shadow" x={184} y={96} width={16} height={188} />
      <g className="s-fence-pickets">
        <polygon points="158,104 162,92 166,104 166,290 158,290" />
        <polygon points="172,104 176,92 180,104 180,290 172,290" />
        <polygon points="186,104 190,92 194,104 194,290 186,290" />
        <rect x={152} y={146} width={48} height={7} rx={2} />
        <rect x={152} y={232} width={48} height={7} rx={2} />
      </g>

      {/* inside: the command, what it can reach, and a graft growing */}
      {pill(258, 112, 104, "graft run")}
      <g className="s-files">
        {note(214, 158, "src/session.rs")}
        {note(214, 182, ".env")}
        {note(214, 206, ":5432")}
      </g>
      {SAPLING.map((seg) => (
        <path key={seg.d} className="s-wood" d={seg.d} />
      ))}
      <g className="s-crown">
        {SAPLING_TIPS.map((seg) => fan(seg.tip[0], seg.tip[1], (seg.angle * 180) / Math.PI, 14, 30))}
      </g>

      {/* outside: a write that never gets in */}
      {pill(92, 150, 132, "write ~/notes.md")}
      <g className="s-attempt">
        <path className="s-write" d="M58 196H142" />
        <polygon className="s-write-head" points="152,196 139,190 139,202" />
        <circle className="s-burst" cx={154} cy={196} r={12} />
        <path className="s-denied" d="M146 184L160 194M160 184L146 194" />
      </g>
      {pill(88, 248, 132, "denied · Landlock")}
      <path className="s-leader" d="M104 234C116 224 130 212 142 202" />
    </>
  ),
};

/** One scene, complete without JavaScript; motion is the stylesheet's job. */
export function Scene({ kind }: { kind: SceneKind }) {
  return (
    <svg className={`scene scene-${kind}`} viewBox="0 0 520 400" role="img" aria-label={LABELS[kind]} preserveAspectRatio="xMidYMid meet">
      {SCENES[kind]}
    </svg>
  );
}
