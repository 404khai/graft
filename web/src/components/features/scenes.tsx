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
 * Motion lives in features.css and only runs while the section is on screen,
 * never under `prefers-reduced-motion: reduce`. Every scene is drawn complete in
 * its static state, which is also what the prerendered HTML holds.
 */

export type SceneKind = "root" | "delta" | "layers" | "radar" | "landing" | "confinement";

const LABELS: Record<SceneKind, string> = {
  root: "One Root: a trunk standing on a visible root system, branching into a chip for each graft.",
  delta: "A twig from Root with many leaves, three highlighted, above two cost bars: a worktree's and a graft's delta.",
  layers: "A trunk built from stacked package planks fed by a layer cache crate, branching into three grafts.",
  radar: "Two orbits crossing at two points, one of them naming an overlap between two agents.",
  landing: "A graft's branch curving down into the history line and joining it at a new commit.",
  confinement: "A fence around a graft run chip and a sapling, with a write from outside stopped at the fence.",
};

/** A graft's name on a chip, at the end of a branch. */
function graft(x: number, y: number, name: string, w = 84) {
  return (
    <g key={name}>
      <rect className="s-chip" x={x - w / 2} y={y - 14} width={w} height={28} rx={8} />
      <text className="s-text" x={x} y={y + 4} textAnchor="middle">
        {name}
      </text>
    </g>
  );
}

function leaf(x: number, y: number, angle: number, highlight = 0) {
  return (
    <g key={`leaf-${x}-${y}`} transform={`rotate(${angle} ${x} ${y})`}>
      {highlight > 0 && (
        <circle className="s-mark" cx={x} cy={y} r={21} style={{ animationDelay: `${(highlight - 1) * 1.3}s` }} />
      )}
      <ellipse className={highlight ? "s-leaf is-hl" : "s-leaf"} cx={x} cy={y} rx={highlight ? 15 : 10} ry={highlight ? 8 : 5.5} />
      {highlight > 0 && <path className="s-vein" d={`M${x - 10} ${y}H${x + 10}`} />}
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

const SCENES: Record<SceneKind, ReactNode> = {
  // Root and its grafts: one trunk standing on a real root system.
  root: (
    <>
      <path className="s-ground" d="M40 296H480" />
      <g className="s-hair-lines">
        <path d="M64 296V304M120 296V302M420 296V302M470 296V304" />
      </g>
      <g className="s-roots">
        <path d="M296 298C292 328 268 342 238 366" />
        <path d="M296 298C302 330 322 344 346 362" />
        <path d="M296 298C295 336 287 354 280 380" />
        <path d="M296 310C303 332 317 340 332 346" className="is-hair" />
        <path d="M295 310C287 328 275 334 259 338" className="is-hair" />
      </g>
      <path className="s-trunk" d="M296 296C294 246 290 206 292 172" />
      <path className="s-trunk is-top" d="M292 174C292 144 296 116 300 96" />
      <path className="s-bark" d="M290 250C289 216 288 196 289 180" />
      <g className="s-branches">
        <path d="M292 192C266 178 238 168 212 160" />
        <path d="M293 164C326 152 358 144 392 136" />
        <path d="M294 124C292 104 296 84 302 72" className="is-thin" />
        <path d="M334 152C344 140 352 130 360 120" className="is-twig" />
        <path d="M240 172C232 164 226 156 222 148" className="is-twig" />
      </g>
      <path className="s-sap-path" d="M295 290C292 230 291 196 292 176" />
      <g className="s-crown">
        <ellipse className="s-leaf" cx={200} cy={176} rx={11} ry={6} transform="rotate(-34 200 176)" />
        <ellipse className="s-leaf" cx={222} cy={148} rx={9} ry={5} transform="rotate(20 222 148)" />
        <ellipse className="s-leaf" cx={386} cy={150} rx={11} ry={6} transform="rotate(28 386 150)" />
        <ellipse className="s-leaf" cx={404} cy={122} rx={9} ry={5} transform="rotate(-16 404 122)" />
        <ellipse className="s-leaf" cx={314} cy={58} rx={11} ry={6} transform="rotate(-48 314 58)" />
        <ellipse className="s-leaf" cx={226} cy={142} rx={9} ry={5} transform="rotate(-58 226 142)" />
        <ellipse className="s-leaf" cx={364} cy={112} rx={9} ry={5} transform="rotate(-58 364 112)" />
        <ellipse className="s-leaf" cx={194} cy={152} rx={8} ry={4.5} transform="rotate(-20 194 152)" />
      </g>
      {graft(212, 160, "auth")}
      {graft(392, 136, "billing")}
      {graft(302, 60, "search")}
      <g>
        <rect className="s-chip" x={104} y={232} width={68} height={28} rx={8} />
        <text className="s-text" x={138} y={251} textAnchor="middle">
          Root
        </text>
        <path className="s-leader" d="M176 246H286" />
      </g>
    </>
  ),

  // The delta: the few leaves that changed, against what a worktree costs.
  delta: (
    <>
      <g>
        <rect className="s-chip" x={40} y={192} width={68} height={28} rx={8} />
        <text className="s-text" x={74} y={211} textAnchor="middle">
          Root
        </text>
      </g>
      <path className="s-branch" d="M108 206C182 178 264 172 340 188C392 198 428 196 462 184" />
      {[
        [132, 190, -38],
        [160, 180, 34],
        [190, 172, -42],
        [222, 168, 28],
        [254, 168, -44],
        [286, 172, 30],
        [318, 180, -40],
        [350, 188, 26],
        [382, 194, -38],
        [414, 194, 24],
        [444, 188, -36],
      ].map(([x, y, a]) => leaf(x, y, a))}
      {leaf(196, 146, -30, 1)}
      {leaf(276, 142, 26, 2)}
      {leaf(352, 154, -34, 3)}
      <g>
        <rect className="s-chip" x={350} y={44} width={152} height={30} rx={8} />
        <text className="s-text" x={426} y={64} textAnchor="middle">
          3 paths changed
        </text>
      </g>
      <path className="s-leader" d="M362 76C352 100 356 122 356 146" />
      <g>
        {note(470, 286, "a worktree", "end")}
        <rect className="s-bar" x={294} y={296} width={176} height={12} rx={6} />
        {note(470, 338, "a graft's delta", "end")}
        <rect className="s-bar is-delta" x={426} y={348} width={44} height={12} rx={6} />
      </g>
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

  // Radar: two orbits crossing, and the function both agents are editing.
  radar: (
    <>
      <g className="s-orbits">
        <circle cx={214} cy={206} r={104} />
        <circle cx={306} cy={206} r={104} />
      </g>
      <g className="s-sweep">
        <path className="s-sweep-line" d="M260 100V312" />
      </g>
      <g className="s-orbit is-a">
        <circle cx={318} cy={206} r={6.5} />
      </g>
      <g className="s-orbit is-b">
        <circle cx={410} cy={206} r={6.5} />
      </g>
      <rect className="s-cross" x={254} y={107} width={12} height={12} rx={2} transform="rotate(45 260 113)" />
      <circle className="s-halo" cx={260} cy={113} r={14} />
      <rect className="s-cross is-quiet" x={254} y={293} width={12} height={12} rx={2} transform="rotate(45 260 299)" />
      <circle className="s-hub" cx={260} cy={206} r={8} />
      {note(260, 234, "Root", "middle")}
      {note(100, 210, "auth", "end")}
      {note(420, 210, "billing")}
      <g>
        <rect className="s-chip" x={330} y={38} width={170} height={52} rx={8} />
        {note(344, 60, "auth × billing")}
        {note(344, 78, "fn refresh_token")}
      </g>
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

  // Confinement: `graft run` fences the process inside its own graft.
  confinement: (
    <>
      <rect className="s-fence" x={150} y={64} width={310} height={252} rx={24} />
      <g className="s-fence-posts">
        <path d="M186 64V54M232 64V54M278 64V54M324 64V54M370 64V54M416 64V54" />
      </g>
      <g>
        <rect className="s-chip" x={186} y={96} width={100} height={28} rx={8} />
        <text className="s-text" x={236} y={115} textAnchor="middle">
          graft run
        </text>
      </g>
      <g className="s-files">
        {note(196, 160, "src/session.rs")}
        {note(196, 182, ".env")}
        {note(196, 204, ":5432")}
      </g>
      <path className="s-sapling" d="M376 282C373 252 374 226 378 204" />
      <path className="s-sapling is-thin" d="M377 236C364 228 356 220 352 212" />
      <path className="s-sapling is-thin" d="M377 222C388 214 394 208 398 200" />
      <g className="s-crown">
        <ellipse className="s-leaf is-hl" cx={366} cy={196} rx={14} ry={7.5} transform="rotate(-30 366 196)" />
        <ellipse className="s-leaf is-hl" cx={402} cy={190} rx={14} ry={7.5} transform="rotate(28 402 190)" />
        <ellipse className="s-leaf is-hl" cx={384} cy={192} rx={12} ry={6.5} transform="rotate(-6 384 192)" />
      </g>
      <g className="s-attempt">
        <circle cx={112} cy={196} r={7} />
        <path className="s-denied" d="M130 184L148 204M148 184L130 204" />
      </g>
      {note(112, 226, "write", "middle")}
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
