import { useEffect, useState } from "react";
import type { BoardResponse, Card } from "../board/types";
import { AppShell } from "../chrome/Shell";
import { VoicePanel } from "./VoicePanel";

/**
 * Voice page. The channel is MOCK. It reads the board projection and records
 * control hooks. It does not open an audio session.
 */
export function VoicePage({ search }: { search: string }) {
  const project = new URLSearchParams(search).get("project") || "jarvis";
  const [cards, setCards] = useState<Card[]>([]);

  useEffect(() => {
    let cancelled = false;
    void fetch(`/v1/projects/${encodeURIComponent(project)}/board`, { cache: "no-store" })
      .then(async (response) => {
        if (!response.ok) return;
        return (await response.json()) as BoardResponse;
      })
      .then((board) => {
        if (cancelled || !board) return;
        setCards(board.lanes.flatMap((column) => column.cards));
      })
      .catch(() => {
        if (!cancelled) setCards([]);
      });
    return () => {
      cancelled = true;
    };
  }, [project]);

  const needs = cards.filter((card) => card.lane === "needs_you");

  return (
    <AppShell active="voice" project={project}>
      <main className="voice-page" data-voice-page="">
        <header className="topbar" data-topbar="">
          <h1>Voice</h1>
        </header>
        <p className="voice-note">
          Board hook: {needs.length === 0 ? "nothing in Needs you" : `${needs.length} in Needs you`}.
        </p>
        <ul data-voice-board="">
          {needs.map((card) => (
            <li key={card.id} data-voice-board-card={card.id}>
              {card.title}
              {card.agent_id ? ` · ${card.agent_id}` : ""}
              {card.needs_input ? ` · ${card.needs_input}` : ""}
            </li>
          ))}
        </ul>
        <VoicePanel project={project} cards={cards} startOpen />
      </main>
    </AppShell>
  );
}
