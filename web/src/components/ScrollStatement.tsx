import { useEffect, useRef, useState, type CSSProperties } from "react";

const HOOK = "Stop duplicating your repo for every agent.";
// Grey to ink: #b4b8b3 -> #0e120f.
const FROM = [0xb4, 0xb8, 0xb3];
const TO = [0x0e, 0x12, 0x0f];
const mix = (t: number) => `rgb(${FROM.map((f, i) => Math.round(f + (TO[i] - f) * t)).join(", ")})`;
const WORDS = HOOK.split(" ");

type Step = {
  term: string;
  title: string;
  body: string;
  points?: string[];
  artifact?: "paths" | "layer" | "landing";
};

/**
 * The four plain-terms cards, in reading order. The copy is the owner's, verbatim.
 */
const STEPS: Step[] = [
  {
    term: "Root",
    title: "One repository, shared.",
    body: "Git's object store and a cache of built layers such as `node_modules`. Read-only to every graft, so it exists once however many agents you run.",
    points: [
      "Each agent gets its own folder that looks and works like a normal git checkout.",
      "Virtual grafts appear in milliseconds, however big the repo is.",
    ],
    artifact: "paths",
  },
  {
    term: "Delta",
    title: "Only what this agent changed.",
    body: "The files a graft has created, edited or deleted, journaled in an op log. A graft is Root with its delta laid over it, so it costs what the agent changes, not what the repo weighs.",
    points: [
      "The folder only stores what that agent changes.",
      "Everything else is read from one shared copy, so ten agents don't cost ten repos of disk.",
    ],
  },
  {
    term: "Dependencies",
    title: "Installed once",
    body: "Dependencies are installed once and shared, so the second agent doesn't wait for `npm install`.",
    artifact: "layer",
  },
  {
    term: "Landing",
    title: "When an agent is done",
    body: "Graft tests its work and lands it as an ordinary git commit.",
    artifact: "landing",
  },
];

/** `code spans` in the owner's copy, as the site renders them elsewhere. */
function Code({ text }: { text: string }) {
  return (
    <>
      {text.split(/`([^`]+)`/).map((part, i) =>
        i % 2 ? <code key={i}>{part}</code> : <span key={i}>{part}</span>,
      )}
    </>
  );
}

/**
 * The artefact in each card is output in the shape graft prints it, quoted from
 * `crates/graft-cli`: `graft path` and `graft ls`'s columns (`grafts.rs`), a
 * layer line from `graft new` (`report_layers`), and `graft land`'s numbered
 * steps and closing line (`land.rs`, `Landing::summary`).
 */
function Artifact({ kind }: { kind: NonNullable<Step["artifact"]> }) {
  if (kind === "layer") {
    return (
      <div className="step-widget">
        <p><span className="prompt">$</span> graft new api-tests</p>
        <p className="w-line">layer node_modules: built (a91c3f0d72b8)</p>
        <p><span className="prompt">$</span> graft new checkout-fix</p>
        <p className="w-line">layer node_modules: reused (a91c3f0d72b8)</p>
      </div>
    );
  }
  if (kind === "landing") {
    return (
      <div className="step-widget">
        <p><span className="prompt">$</span> graft land api-tests --no-push</p>
        <p className="w-line">1. integrate: api-tests → main 4f2a1c9e2b01 (1 commit)</p>
        <p className="w-line">2. commit: committed 9c41ab3d5f20 on main</p>
        <p className="w-line">3. landing: 12 paths (8 added, 3 modified, 1 deleted)</p>
        <p className="w-dim">landed api-tests on main (9c41ab3d5f20)</p>
      </div>
    );
  }
  return (
    <div className="step-widget">
      <p><span className="prompt">$</span> graft path api-tests</p>
      <p className="w-path">~/.graft/roots/3f8c1a4e5b90d7c2a6e4f1b3d8c05a97/mounts/api-tests</p>
      <p><span className="prompt">$</span> graft ls</p>
      <p className="w-head"><span>NAME</span><span>CHANGED</span><span>DISK</span></p>
      <p className="w-row"><span>api-tests</span><span>3</span><span>1.2 MiB</span></p>
    </div>
  );
}

/**
 * The page pins while you scroll through this section, and the hook fills in
 * word by word from grey to ink. Then the plain-terms cards answer it. Without
 * JavaScript, or with reduced motion, the hook is simply shown in ink.
 */
export function ScrollStatement() {
  const pin = useRef<HTMLDivElement>(null);
  // 1 = fully inked: what the prerendered HTML shows before the client takes over.
  const [progress, setProgress] = useState(1);

  useEffect(() => {
    if (matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    const update = () => {
      const el = pin.current;
      if (!el) return;
      const r = el.getBoundingClientRect();
      const travel = r.height - window.innerHeight;
      // Finish inking a little before the section unpins.
      setProgress(travel > 0 ? Math.min(1, Math.max(0, -r.top / (travel * 0.85))) : 1);
    };
    update();
    // Seven words: cheap enough to update straight from the scroll event.
    window.addEventListener("scroll", update, { passive: true });
    window.addEventListener("resize", update);
    return () => {
      window.removeEventListener("scroll", update);
      window.removeEventListener("resize", update);
    };
  }, []);

  return (
    <section className="statement-sec" aria-labelledby="hook">
      <div ref={pin} className="hook-pin">
        <div className="hook-sticky">
          <span className="eyebrow">Why Graft</span>
          <h2 id="hook" className="hook">
            {WORDS.map((w, i) => {
              // Each word inks over its own slice of the scroll.
              const t = Math.min(1, Math.max(0, progress * WORDS.length - i));
              return (
                <span key={i} style={{ color: mix(t) }}>
                  {w}{i < WORDS.length - 1 ? " " : ""}
                </span>
              );
            })}
          </h2>
          <p className="hook-aside">
            Each graft is a view of one shared <b>Root</b> plus a private <b>delta</b>, so it costs
            only what the agent changes.
          </p>
        </div>
      </div>

      <div className="plain">
        {/* One filter, shared by every panel: turbulence grain pushed through a
            discrete transfer, so the panel dithers instead of glowing. */}
        <svg className="plain-defs" aria-hidden="true" focusable="false">
          <defs>
            <filter id="rd-dither" x="-6%" y="-6%" width="112%" height="112%" colorInterpolationFilters="sRGB">
              <feTurbulence type="fractalNoise" baseFrequency="0.62" numOctaves="1" seed="9" result="noise" />
              <feColorMatrix
                in="noise"
                type="matrix"
                values="0.34 0.33 0.33 0 0  0.34 0.33 0.33 0 0  0.34 0.33 0.33 0 0  0 0 0 0 1"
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

        <div className="plain-head">
          <span className="eyebrow">In plain terms</span>
          <p className="plain-lede">
            Graft gives every AI coding agent its own copy of your project, without copying it.
          </p>
        </div>

        <ol className="plain-row">
          {STEPS.map((s, i) => (
            <li className="step" key={s.term} style={{ "--i": i } as CSSProperties}>
              <span className="step-panel" aria-hidden="true" />
              <div className="step-card">
                <p className="step-label">
                  <span className="step-n">{String(i + 1).padStart(2, "0")}</span>
                  <span className="step-term">{s.term}</span>
                </p>
                <h3 className="step-title">{s.title}</h3>
                <p className="step-body"><Code text={s.body} /></p>
                {s.points && (
                  <ul className="step-list">
                    {s.points.map((point) => (
                      <li key={point}><Code text={point} /></li>
                    ))}
                  </ul>
                )}
                {s.artifact && <Artifact kind={s.artifact} />}
              </div>
            </li>
          ))}
        </ol>

        <a className="plain-more" href="/blog/why-worktrees-break-down">
          Why worktrees break down, with the numbers
        </a>
      </div>
    </section>
  );
}
