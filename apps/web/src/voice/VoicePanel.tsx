import { useCallback, useEffect, useState } from "react";
import type { Card } from "../board/types";

interface TranscriptLine {
  label: string;
  role: string;
  text: string;
}

interface Pending {
  command_id: string;
  card_id: string | null;
  detail: string;
  readback: string;
}

interface VoiceBody {
  label: string;
  live: boolean;
  executed: boolean;
  hook: string;
  announcements: string[];
  pending: Pending | null;
  transcript: TranscriptLine[];
}

/**
 * Board and control hooks for the MOCK voice channel.
 * The board projection supplies Needs-you cards. The daemon maps text.
 * This panel does not open a microphone or move a card.
 */
export function VoicePanel({
  project,
  cards,
  startOpen = false,
}: {
  project: string;
  cards: Card[];
  startOpen?: boolean;
}) {
  const needsKey = cards
    .filter((card) => card.lane === "needs_you")
    .map((card) => `${card.id}:${card.needs_input ?? ""}`)
    .join("|");
  const [body, setBody] = useState<VoiceBody | null>(null);
  const [text, setText] = useState("");
  const [offline, setOffline] = useState(false);
  const [open, setOpen] = useState(startOpen);

  useEffect(() => {
    let cancelled = false;
    void fetch(`/v1/projects/${encodeURIComponent(project)}/voice`, { cache: "no-store" })
      .then(async (response) => {
        if (!response.ok) throw new Error(String(response.status));
        return (await response.json()) as VoiceBody;
      })
      .then((next) => {
        if (!cancelled) {
          setBody(next);
          setOffline(false);
        }
      })
      .catch(() => {
        if (!cancelled) setOffline(true);
      });
    return () => {
      cancelled = true;
    };
  }, [needsKey, project]);

  const send = useCallback(
    async (utterance: string) => {
      const trimmed = utterance.trim();
      if (!trimmed) return;
      try {
        const response = await fetch(`/v1/projects/${encodeURIComponent(project)}/voice`, {
          method: "POST",
          headers: { "content-type": "application/json" },
          body: JSON.stringify({ text: trimmed }),
        });
        if (!response.ok) {
          setOffline(true);
          return;
        }
        setBody((await response.json()) as VoiceBody);
        setOffline(false);
        setText("");
      } catch {
        setOffline(true);
      }
    },
    [project],
  );

  const live = body?.live === true;
  const executed = body?.executed === true;

  return (
    <section
      className="voice-stub"
      data-voice-channel=""
      data-voice-label="MOCK"
      data-voice-live={live ? "true" : "false"}
      data-voice-executed={executed ? "true" : "false"}
      data-voice-hook={body?.hook ?? "none"}
      data-voice-offline={offline ? "yes" : "no"}
    >
      <header>
        <h2>
          Voice <span data-voice-mock="">MOCK</span>
        </h2>
        <button
          type="button"
          data-voice-open=""
          aria-expanded={open}
          onClick={() => setOpen((current) => !current)}
        >
          {open ? "Hide" : "Open"}
        </button>
      </header>
      {open ? (
        <>
          <p data-voice-session="">No audio session. This stub does not call a voice provider.</p>
          <p className="voice-note">
            Board hook reads Needs you. Control hook records an answer, merge, deploy, or delete
            only after confirmation, and does not run it.
          </p>
          {offline ? (
            <p data-voice-disconnected="">MOCK voice channel. Not connected. No audio session.</p>
          ) : null}
          <ul data-voice-announcements="">
            {(body?.announcements ?? []).map((sentence) => (
              <li key={sentence}>{sentence}</li>
            ))}
          </ul>
          <ol data-voice-transcript="">
            {(body?.transcript ?? []).map((line, index) => (
              <li key={`${line.role}-${index}`} data-voice-line={line.role}>
                <span data-voice-line-label="">{line.label}</span> {line.text}
              </li>
            ))}
          </ol>
          {body?.pending ? (
            <div data-voice-confirm="">
              <p data-voice-readback="">{body.pending.readback}</p>
              <button type="button" data-voice-confirm-yes="" onClick={() => void send("yes")}>
                Confirm
              </button>
              <button type="button" data-voice-confirm-no="" onClick={() => void send("no")}>
                Cancel
              </button>
            </div>
          ) : null}
          <form
            data-voice-form=""
            onSubmit={(event) => {
              event.preventDefault();
              void send(text);
            }}
          >
            <label>
              Text
              <input
                data-voice-text=""
                value={text}
                onChange={(event) => setText(event.target.value)}
              />
            </label>
            <button type="submit" data-voice-send="">
              Send
            </button>
          </form>
        </>
      ) : null}
    </section>
  );
}
