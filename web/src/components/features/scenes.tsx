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
 * hand, and that vocabulary is boxes, not nature: `pill` for anything labelled
 * (square corners, one 1px stroke, one type size), planks and crates for
 * anything stored, `track`/`fill` for any bar (one height, one colour ramp), and
 * square-cornered rails for anything that branches.
 *
 * Motion lives in features.css and only runs while the section is on screen,
 * never under `prefers-reduced-motion: reduce`. Every scene is drawn complete in
 * its static state, which is also what the prerendered HTML holds.
 */

export type SceneKind = "root" | "delta" | "layers" | "radar" | "landing" | "confinement";

const LABELS: Record<SceneKind, string> = {
  root: "One Root: a block of shared objects over a stack of cached layers, with a rail to each graft and a bar for the delta each one holds.",
  delta: "Two schematics joined by two square connectors: Root's card of unchanged grey paths, and the auth graft's delta on a dark card, where the paths it changed are solid green. One connector carries the changed paths, the other carries everything else that stays shared.",
  layers: "A trunk built from stacked package planks fed by a layer cache crate, branching into three grafts.",
  radar: "Two grafts' edits sweeping along arcs toward the one file they both touch, crossing at a marked point above it.",
  landing: "A graft's branch curving down into the history line and joining it at a new commit.",
  confinement: "A write from outside a graft turned back at its border: the arrow stops at the edge, the refusal sits outside it, and the graft's own blocks stand inside.",
};

/** A labelled pill: one radius, one stroke weight, one type size, in every scene. */
function pill(x: number, y: number, w: number, text: string, tone: "light" | "green" = "light") {
  return (
    <g key={`pill-${text}`}>
      <rect className={tone === "green" ? "s-pill is-green" : "s-pill"} x={x - w / 2} y={y - 14} width={w} height={28} />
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
      <rect className="s-track" x={x} y={y} width={w} height={9} />
      <rect className={`s-fill${tone === "graft" ? " is-graft" : ""}`} x={x} y={y} width={Math.max(9, w * share)} height={9} />
    </g>
  );
}


const SCENES: Record<SceneKind, ReactNode> = {
  // Root: one shared store and its layer cache, with a rail to every graft.
  root: (
    <>
      {/* the store: one block holding the shared objects above the built layers */}
      <rect className="s-panel" x={64} y={56} width={180} height={248} />
      <text className="s-text" x={84} y={84}>Root</text>
      {Array.from({ length: 16 }, (_, i) => (
        <rect
          key={i}
          className={[1, 5, 6, 10, 14].includes(i) ? "s-cell is-cached" : "s-cell"}
          x={84 + (i % 4) * 34}
          y={102 + Math.floor(i / 4) * 28}
          width={26}
          height={22}
        />
      ))}
      <path className="s-rowline" d="M84 216H224" />
      {note(84, 238, "layer cache")}
      <g className="s-stack">
        {[250, 276].map((y) => (
          <rect key={y} className="s-plank" x={84} y={y} width={140} height={22} />
        ))}
      </g>

      {/* one rail per graft, bracketed off the store with right angles */}
      <g className="s-rail">
        <path d="M244 158H290" />
        <path d="M290 100V216" />
        <path d="M290 100H336M290 158H336M290 216H336" />
      </g>

      {note(380, 78, "grafts", "middle")}
      {note(470, 78, "delta", "middle")}
      {graft(380, 104, "auth")}
      {graft(380, 162, "billing")}
      {graft(380, 220, "search")}
      <path className="s-rowline" d="M424 104H442M424 162H442M424 220H442" />
      {track(448, 100, 56, 0.22, "graft")}
      {track(448, 158, 56, 0.46, "graft")}
      {track(448, 216, 56, 0.3, "graft")}
    </>
  ),

  // The delta: Root's card, and the auth graft's few changed paths on a dark card.
  delta: (
    <>
      {/* Root: the whole repo, every path unchanged and quiet */}
      <rect className="s-panel" x={36} y={44} width={208} height={242} />
      {note(54, 70, "Root · whole repo")}
      {[
        ["src/session.rs", 102],
        ["src/routes.ts", 134],
        ["src/db.rs", 166],
        ["web/app.tsx", 198],
        ["package.json", 230],
      ].map(([name, y]) => (
        <g key={String(name)}>
          <rect className="s-dot is-quiet" x={54} y={Number(y) - 8} width={6} height={6} />
          {note(70, Number(y), String(name))}
          <path className="s-rowline" d={`M54 ${Number(y) + 10}H226`} />
        </g>
      ))}

      {/* the connector that carries the paths this graft changed */}
      <path className="s-wire" d="M244 102H272V177H300" />
      <text className="s-note is-strong" x={250} y={94}>changed</text>
      <polygon className="s-wire-head" points="300,177 290,172 290,182" />

      {/* the connector that carries everything staying shared */}
      <path className="s-wire is-shared" d="M244 230H284V272H300" />
      {note(250, 222, "shared")}
      <polygon className="s-wire-head is-shared" points="300,272 290,267 290,277" />

      {/* the graft's delta: dark card, changed paths solid, everything else quiet */}
      <rect className="s-panel is-dark" x={300} y={126} width={188} height={186} />
      <text className="s-text on-dark" x={316} y={152}>auth · delta</text>
      <rect className="s-solid" x={316} y={160} width={156} height={24} />
      <text className="s-note is-strong" x={326} y={177}>src/session.rs</text>
      <rect className="s-solid" x={316} y={192} width={156} height={24} />
      <text className="s-note is-strong" x={326} y={209}>src/routes.ts</text>
      <text className="s-note on-sprout" x={316} y={242}>+1 more path</text>
      <text className="s-note on-dark" x={316} y={274}>everything else is shared</text>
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
      <rect className="s-cross" x={254} y={154} width={12} height={12} transform="rotate(45 260 160)" />
      <rect className="s-panel" x={172} y={66} width={176} height={48} />
      {note(260, 86, "same symbol", "middle")}
      {note(260, 103, "auth × billing", "middle")}
      <path className="s-leader" d="M260 116V146" />

      {/* the file both agents are editing, held in Root */}
      <rect className="s-panel" x={196} y={182} width={128} height={64} />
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

  // Confinement: a write turned back at the graft's border, its own blocks inside.
  confinement: (
    <>
      {/* the bounded region: a hard border with corner ticks */}
      <rect className="s-field" x={176} y={72} width={296} height={228} />
      <rect className="s-bound" x={176} y={72} width={296} height={228} />
      <g className="s-tick">
        <path d="M176 54V68M176 72H162M176 72V68" />
        <path d="M472 54V68M472 72H486M472 72V68" />
        <path d="M176 318V304M176 300H162M176 300V304" />
        <path d="M472 318V304M472 300H486M472 300V304" />
      </g>

      {/* inside: what the graft holds */}
      {pill(262, 108, 104, "graft run")}
      <g className="s-stack">
        {[148, 180, 212].map((y) => (
          <rect key={y} className="s-plank" x={210} y={y} width={108} height={24} />
        ))}
      </g>
      <g className="s-files">
        {note(210, 262, "src/")}
        {note(300, 262, "ports")}
        {note(388, 262, ".env")}
      </g>

      {/* outside: a write that arrives, stops at the border and is turned back */}
      {pill(96, 140, 132, "write ~/notes.md")}
      <g className="s-attempt">
        <path className="s-write" d="M60 196H166" />
        <polygon className="s-write-head" points="176,196 163,190 163,202" />
        <path className="s-bounce" d="M170 188V166H118" />
        <polygon className="s-bounce-head" points="106,166 120,160 120,172" />
      </g>
      {pill(92, 248, 132, "denied · Landlock")}
      <path className="s-leader" d="M110 234C124 226 144 210 156 202" />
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
