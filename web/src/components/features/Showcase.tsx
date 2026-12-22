import { useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { Icon } from "../Icon";
import { useVisible } from "../art/useVisible";
import { Scene, type SceneKind } from "./scenes";
import "../features.css";

type Point = {
  id: string;
  chip: string;
  /** The tab label: the vocabulary word the point is about. */
  tab: string;
  title: string;
  body: string;
  facts?: { label: string; text: string }[];
  href: string;
  more: string;
  scene: SceneKind;
  /** The UI card floating on the illustration: output in the shape graft prints it. */
  float: { label: string; text: string };
};

const GLYPHS: Record<string, ReactNode> = {
  root: <><path d="M12 21v-8" /><path d="M12 13C9 13 7 10 6 7" /><path d="M12 13c3 0 5-3 6-6" /><path d="M12 21c-2-1-3-2-4-4" /></>,
  delta: <><path d="M4 19c5-7 11-11 16-13" /><path d="M9 15c0-4 2-6 5-7 0 4-2 6-5 7z" /><path d="M15 10c0-3 2-5 5-6 0 3-2 5-5 6z" /></>,
  layers: <><rect x="4" y="4" width="16" height="4" rx="1.5" /><rect x="4" y="10" width="16" height="4" rx="1.5" /><rect x="4" y="16" width="16" height="4" rx="1.5" /></>,
  radar: <><circle cx="9" cy="12" r="7" /><circle cx="15" cy="12" r="7" /><circle cx="12" cy="12" r="1.5" /></>,
  landing: <><path d="M4 7h9c4 0 7 3 7 7v3" /><path d="M4 19h20" /><circle cx="20" cy="19" r="2" /><circle cx="7" cy="7" r="2" /></>,
  confinement: <><path d="M4 9l4-4 4 4 4-4 4 4" /><path d="M4 9v11h16V9" /><path d="M9 20v-6M15 20v-6" /></>,
};

const POINTS: Point[] = [
  {
    id: "root",
    chip: "Root",
    tab: "Root",
    title: "One Root. Every graft a branch.",
    body: "Root is the repository's object store plus a cache of built layers, shared read-only. An agent gets its own folder that looks and works like a checkout, and creating one writes metadata rather than files, so it appears in milliseconds however big the repo is.",
    href: "/docs/concepts",
    more: "Root, grafts and deltas",
    scene: "root",
    float: { label: "graft ls", text: "auth · 3 changed · 1.2 MiB" },
  },
  {
    id: "delta",
    chip: "Delta",
    tab: "Delta",
    title: "Only what this agent changed.",
    body: "Every write, rename and delete is journaled in an op log inside the graft's private delta. A graft is Root with its delta laid over it, so the folder only stores that agent's work and ten agents don't cost ten repos of disk.",
    href: "/docs/concepts",
    more: "How the delta is stored",
    scene: "delta",
    float: { label: "delta", text: "3 paths changed · everything else shared" },
  },
  {
    id: "layers",
    chip: "Layers",
    tab: "Layers",
    title: "Installed once, shared by every graft.",
    body: "Dependency trees and build output are keyed by the hash of their inputs and built once. Every graft after the first starts with node_modules already in place, so nobody waits for the install again.",
    href: "/docs/blueprints",
    more: "Layers in graft.toml",
    scene: "layers",
    float: { label: "graft new api", text: "layer node_modules: reused (a91c3f0d72b8)" },
  },
  {
    id: "radar",
    chip: "Radar",
    tab: "Radar",
    title: "See collisions while agents work, not at merge time.",
    body: "Writes are journaled centrally, so Radar names the overlap while it is still cheap to fix.",
    facts: [
      { label: "path", text: "src/routes.ts · different functions" },
      { label: "symbol", text: "src/session.rs · fn refresh_token" },
      { label: "behaviour", text: "passes alone, fails together: a speculative merge" },
    ],
    href: "/docs/radar",
    more: "What Radar compares",
    scene: "radar",
    float: { label: "graft radar", text: "auth × billing · symbol overlap" },
  },
  {
    id: "landing",
    chip: "Integrate",
    tab: "Landing",
    title: "A merge queue that tests before it lands.",
    body: "Integrate rebases the delta onto Root, merges it structurally with Mergiraf and runs the test gate. What lands is an ordinary git commit, so CI, review and GitHub keep working unchanged.",
    facts: [
      { label: "01", text: "rebase onto Root" },
      { label: "02", text: "structural merge · Mergiraf" },
      { label: "03", text: "test gate" },
      { label: "04", text: "plain git commit" },
    ],
    href: "/docs/integrate",
    more: "The Integrate queue",
    scene: "landing",
    float: { label: "graft land auth", text: "landed auth on main (9c41ab3d5f20)" },
  },
  {
    id: "confinement",
    chip: "Confinement",
    tab: "Confinement",
    title: "Confined to its own graft.",
    body: "graft run puts the process under Landlock on Linux or Seatbelt on macOS, so it can only write inside its graft. Isolation is a guarantee, not a prompt.",
    facts: [
      { label: "Blueprint", text: "A private runtime per graft: ports, Postgres databases, Docker volumes and .env, declared once in graft.toml." },
      { label: "Bud & Ring", text: "Fork, checkpoint, rewind. Try two approaches at once and back out of the bad one." },
    ],
    href: "/docs/reference",
    more: "graft run and the sandbox",
    scene: "confinement",
    float: { label: "graft run auth -- cargo test", text: "write outside the graft: denied" },
  },
];

const STEP: Record<string, number> = { ArrowRight: 1, ArrowLeft: -1 };
/** How long a tab stays put before the next one shows itself. */
const ADVANCE_MS = 7000;
/** How long a pointer has to rest in the section before that counts as interest. */
const HOVER_MS = 1200;

/**
 * In plain terms: one tab per piece of Graft, a pointer-tail tab row above a
 * card that swaps wholesale. It is the page's plain-language section, where the
 * stepped dither cards used to be. Every panel ships in the HTML (inactive ones
 * are `hidden`), so the copy and all six illustrations survive with JavaScript
 * off; motion arms once the section is on screen and never under reduced motion,
 * and the dither on the panel is a still texture either way.
 *
 * The tabs advance on their own every `ADVANCE_MS` until the person touches
 * them, once: a click, a key on the tablist, a focus inside the section, or a
 * resting pointer all stop the timer for good. Nothing is scheduled at all
 * under reduced motion, advances never move focus, and the swap is the panels'
 * own motion, not a fade.
 */
export function Showcase() {
  const host = useRef<HTMLElement>(null);
  const seen = useVisible(host, true);
  const [armed, setArmed] = useState(false);
  const [active, setActive] = useState(0);
  const [auto, setAuto] = useState(true);
  const tabs = useRef<(HTMLButtonElement | null)[]>([]);

  useEffect(() => setArmed(!matchMedia("(prefers-reduced-motion: reduce)").matches), []);

  // Advance on a timer until the person shows interest, then never again.
  useEffect(() => {
    if (!auto || !seen) return;
    if (matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    const timer = setInterval(() => {
      if (document.hidden) return;
      // Only the panel changes: focus stays where the person put it.
      setActive((i) => (i + 1) % POINTS.length);
    }, ADVANCE_MS);
    return () => clearInterval(timer);
  }, [auto, seen]);

  // A resting pointer counts as interest; a passing one does not.
  useEffect(() => {
    const el = host.current;
    if (!el || !auto) return;
    let rest: ReturnType<typeof setTimeout> | undefined;
    const start = () => { rest = setTimeout(() => setAuto(false), HOVER_MS); };
    const cancel = () => clearTimeout(rest);
    el.addEventListener("pointerenter", start);
    el.addEventListener("pointerleave", cancel);
    return () => {
      clearTimeout(rest);
      el.removeEventListener("pointerenter", start);
      el.removeEventListener("pointerleave", cancel);
    };
  }, [auto]);

  function select(i: number) {
    setAuto(false);
    const next = Math.max(0, Math.min(POINTS.length - 1, i));
    setActive(next);
    tabs.current[next]?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }

  function onKeyDown(e: KeyboardEvent) {
    setAuto(false);
    const step = STEP[e.key];
    const next = e.key === "Home" ? 0 : e.key === "End" ? POINTS.length - 1 : step ? active + step : null;
    if (next === null) return;
    e.preventDefault();
    if (next < 0 || next >= POINTS.length) return;
    tabs.current[next]?.focus();
    select(next);
  }

  const live = seen && armed;

  return (
    <section
      ref={host}
      className={`showcase-section${live ? " is-live" : ""}`}
      id="plain-terms"
      onFocusCapture={() => setAuto(false)}
    >
      {/* The dither from the stepped cards, kept: turbulence grain pushed
          through a discrete transfer, so the panel below stipples instead of
          glowing. One filter, shared by every panel of the showcase. */}
      <svg className="show-defs" aria-hidden="true" focusable="false">
        <defs>
          <filter id="show-dither" x="-6%" y="-6%" width="112%" height="112%" colorInterpolationFilters="sRGB">
            <feTurbulence type="fractalNoise" baseFrequency="0.62" numOctaves="1" seed="9" result="noise" />
            <feColorMatrix
              in="noise"
              type="matrix"
              values="0.34 0.33 0.33 0  0  0.34 0.33 0.33 0  0  0.34 0.33 0.33 0  0  0 0 0 0 1"
              result="grain"
            />
            <feComposite in="grain" in2="SourceGraphic" operator="arithmetic" k2="0.85" k3="0.8" k4="0" result="grainy" />
            <feComposite in="grainy" in2="SourceGraphic" operator="in" result="shaped" />
            <feComponentTransfer in="shaped">
              <feFuncA type="discrete" tableValues="0 0.13 0.26 0.39 0.52 0.65 0.78 1" />
            </feComponentTransfer>
          </filter>
        </defs>
      </svg>

      <div className="section-head">
        <div>
          <span className="eyebrow">In plain terms</span>
          <h2>Graft gives every AI coding agent its own copy of your project, without copying it.</h2>
        </div>
        <p>Six tabs: what each piece is, and the output graft prints when it does it.</p>
      </div>

      <div className="showcase">
        <div className="show-tabs">
          <button
            type="button"
            className="show-arrow"
            aria-label="Previous feature"
            aria-controls="feature-tabs"
            disabled={active === 0}
            onClick={() => select(active - 1)}
          >
            <Icon name="arrow-left" size={18} />
          </button>

          <div className="show-rail" role="tablist" aria-label="What Graft adds" id="feature-tabs" onKeyDown={onKeyDown}>
            {POINTS.map((p, i) => (
              <button
                key={p.id}
                type="button"
                role="tab"
                id={`feature-tab-${p.id}`}
                aria-selected={i === active}
                aria-controls={`feature-panel-${p.id}`}
                tabIndex={i === active ? 0 : -1}
                ref={(el) => { tabs.current[i] = el; }}
                onClick={() => select(i)}
              >
                <svg viewBox="0 0 24 24" aria-hidden="true" fill="none" stroke="currentColor" strokeWidth={1.7} strokeLinecap="round" strokeLinejoin="round">
                  {GLYPHS[p.id]}
                </svg>
                {p.tab}
              </button>
            ))}
          </div>

          <button
            type="button"
            className="show-arrow"
            aria-label="Next feature"
            aria-controls="feature-tabs"
            disabled={active === POINTS.length - 1}
            onClick={() => select(active + 1)}
          >
            <Icon name="arrow-right" size={18} />
          </button>
        </div>

        <div className="show-stage">
          {POINTS.map((p, i) => (
            <div
              key={p.id}
              role="tabpanel"
              id={`feature-panel-${p.id}`}
              aria-labelledby={`feature-tab-${p.id}`}
              tabIndex={0}
              hidden={i !== active}
              className="show-panel"
            >
              <div className="show-copy">
                <span className="show-chip">
                  <svg viewBox="0 0 24 24" aria-hidden="true" fill="none" stroke="currentColor" strokeWidth={1.7} strokeLinecap="round" strokeLinejoin="round">
                    {GLYPHS[p.id]}
                  </svg>
                  {p.chip}
                </span>
                <h3>{p.title}</h3>
                <p className="show-body">{p.body}</p>
                {p.facts && (
                  <ul className="show-facts">
                    {p.facts.map((f) => (
                      <li key={f.label}>
                        <b>{f.label}</b>
                        <span>{f.text}</span>
                      </li>
                    ))}
                  </ul>
                )}
                <a className="show-more" href={p.href}>
                  {p.more} <Icon name="arrow-right" size={14} />
                </a>
              </div>

              <div className="show-art">
                <Scene kind={p.scene} />
                <div className="show-float">
                  <span>{p.float.label}</span>
                  <b>{p.float.text}</b>
                </div>
              </div>
            </div>
          ))}
        </div>

        <a className="show-foot" href="/blog/why-worktrees-break-down">
          Why worktrees break down, with the numbers
        </a>
      </div>
    </section>
  );
}
