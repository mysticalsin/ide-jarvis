/**
 * Static SVG fallback for the title-bar presence.
 * The particle orb is WebGL and moves only on real voice and board events.
 * This mark is not that orb, so it is labeled MOCK.
 */
export function PresenceMark() {
  return (
    <span className="presence" data-presence="" data-orb="idle">
      <svg className="presence-orb" viewBox="0 0 22 22" aria-hidden="true">
        <circle cx="11" cy="11" r="8" fill="none" stroke="currentColor" strokeWidth="1" opacity="0.55" />
        <path d="M4.2 13.2a7.2 7.2 0 0 0 13.6 0" fill="none" stroke="currentColor" strokeWidth="1.4" />
      </svg>
      <span className="presence-mock">MOCK</span>
    </span>
  );
}
