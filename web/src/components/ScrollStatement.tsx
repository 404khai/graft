import { useEffect, useRef, useState } from "react";

const HOOK = "Stop duplicating your repo for every agent.";
// Grey to ink: #b4b8b3 -> #0e120f.
const FROM = [0xb4, 0xb8, 0xb3];
const TO = [0x0e, 0x12, 0x0f];
const mix = (t: number) => `rgb(${FROM.map((f, i) => Math.round(f + (TO[i] - f) * t)).join(", ")})`;
const WORDS = HOOK.split(" ");

/**
 * The page pins while you scroll through this section, and the hook fills in
 * word by word from grey to ink. Without JavaScript, or with reduced motion,
 * the hook is simply shown in ink.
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
    </section>
  );
}
