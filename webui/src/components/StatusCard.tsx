import type { TranslateFn } from "../i18n";
import type { StatusResponse } from "../types";
import { IconAlert, IconOverview, IconPause, IconPauseCircle, IconPlay, IconRefresh } from "./Icons";

const COOKIE_SHAPE =
  "M24.0 0.2L24.8 0.3L25.6 0.6L26.4 1.0L27.2 1.5L27.9 2.1L28.5 2.8L29.1 3.3L29.8 3.9L30.4 4.3L31.1 4.6L31.8 4.8L32.5 4.9L33.3 4.9L34.2 4.8L35.1 4.8L36.0 4.8L36.9 4.8L37.8 5.0L38.6 5.3L39.3 5.8L39.8 6.4L40.3 7.1L40.6 7.9L40.9 8.8L41.0 9.7L41.1 10.6L41.2 11.5L41.4 12.3L41.6 13.0L41.9 13.7L42.3 14.3L42.8 14.8L43.4 15.3L44.1 15.9L44.9 16.4L45.6 17.0L46.2 17.6L46.8 18.3L47.2 19.1L47.4 19.9L47.4 20.7L47.3 21.5L47.1 22.4L46.7 23.2L46.2 24.0L45.7 24.8L45.2 25.5L44.8 26.2L44.5 26.9L44.3 27.6L44.3 28.3L44.3 29.1L44.5 29.9L44.7 30.7L44.9 31.6L45.0 32.5L45.1 33.4L45.1 34.3L44.9 35.1L44.6 35.9L44.1 36.5L43.4 37.1L42.7 37.6L41.9 38.0L41.0 38.3L40.1 38.5L39.3 38.8L38.5 39.1L37.9 39.4L37.3 39.8L36.8 40.3L36.3 40.9L35.9 41.6L35.5 42.4L35.1 43.2L34.6 44.0L34.1 44.8L33.5 45.4L32.9 46.0L32.1 46.3L31.3 46.5L30.5 46.5L29.6 46.4L28.7 46.2L27.9 45.9L27.0 45.5L26.2 45.2L25.5 44.9L24.7 44.7L24.0 44.6L23.3 44.7L22.5 44.9L21.8 45.2L21.0 45.5L20.1 45.9L19.3 46.2L18.4 46.4L17.5 46.5L16.7 46.5L15.9 46.3L15.1 46.0L14.5 45.4L13.9 44.8L13.4 44.0L12.9 43.2L12.5 42.4L12.1 41.6L11.7 40.9L11.2 40.3L10.7 39.8L10.1 39.4L9.5 39.1L8.7 38.8L7.9 38.5L7.0 38.3L6.1 38.0L5.3 37.6L4.6 37.1L3.9 36.5L3.4 35.9L3.1 35.1L2.9 34.3L2.9 33.4L3.0 32.5L3.1 31.6L3.3 30.7L3.5 29.9L3.7 29.1L3.7 28.3L3.7 27.6L3.5 26.9L3.2 26.2L2.8 25.5L2.3 24.8L1.8 24.0L1.3 23.2L0.9 22.4L0.7 21.5L0.6 20.7L0.6 19.9L0.8 19.1L1.2 18.3L1.8 17.6L2.4 17.0L3.1 16.4L3.9 15.9L4.6 15.3L5.2 14.8L5.7 14.3L6.1 13.7L6.4 13.0L6.6 12.3L6.8 11.5L6.9 10.6L7.0 9.7L7.1 8.8L7.4 7.9L7.7 7.1L8.2 6.4L8.7 5.8L9.4 5.3L10.2 5.0L11.1 4.8L12.0 4.8L12.9 4.8L13.8 4.8L14.7 4.9L15.5 4.9L16.2 4.8L16.9 4.6L17.6 4.3L18.2 3.9L18.9 3.3L19.5 2.8L20.1 2.1L20.8 1.5L21.6 1.0L22.4 0.6L23.2 0.3Z";
const CIRCLE_SHAPE = "M24 1a23 23 0 1 0 0 46a23 23 0 1 0 0-46Z";

interface StatusCardProps {
  status: StatusResponse;
  busy: boolean;
  canAct: boolean;
  t: TranslateFn;
  onTogglePause: () => void;
  onRefresh: () => void;
}

export function StatusCard({ status, busy, canAct, t, onTogglePause, onRefresh }: StatusCardProps) {
  const stateTitle = t(`status.${status.state}`);
  // Everything else means that nothing is filtered, so it looks the same.
  const look = status.state === "active" || status.state === "paused" ? status.state : "offline";

  const sessionParts: string[] = [];
  if (status.stats.ads_blocked > 0) {
    sessionParts.push(t("home.session_ads", { n: status.stats.ads_blocked }));
  }
  if (status.stats.shorts_filtered > 0) {
    sessionParts.push(t("home.session_shorts", { n: status.stats.shorts_filtered }));
  }
  if (status.stats.segments_skipped > 0) {
    sessionParts.push(t("home.session_sponsors", { n: status.stats.segments_skipped }));
  }

  const stateDesc =
    status.state === "active" && sessionParts.length > 0
      ? sessionParts.join(" · ")
      : t(`status.${status.state}_desc`);

  return (
    <section class={`hero-card state-${look}`} aria-label={stateTitle}>
      <div class="hero-top">
        <div class="hero-lead">
          <span class={`hero-state-ico state-${look}`} aria-hidden="true">
            <svg class="hero-shape" viewBox="0 0 48 48">
              <path d={status.state === "active" ? COOKIE_SHAPE : CIRCLE_SHAPE} />
            </svg>
            {status.state === "active" ? (
              <IconOverview className="dp-ico-lg" />
            ) : status.state === "paused" ? (
              <IconPauseCircle className="dp-ico-lg" />
            ) : (
              <IconAlert className="dp-ico-lg" />
            )}
          </span>
          <div class="hero-state-block">
            <div class="status-row">{stateTitle}</div>
            <p class="hero-desc">{stateDesc}</p>
          </div>
        </div>

        {status.running ? (
          <button
            type="button"
            class={`m3-btn ${status.paused ? "m3-btn-filled" : "hero-action-btn"}`}
            disabled={busy || !canAct}
            onClick={onTogglePause}
          >
            {status.paused ? <IconPlay className="dp-ico-sm" /> : <IconPause className="dp-ico-sm" />}
            <span>{status.paused ? t("action.resume") : t("action.pause")}</span>
          </button>
        ) : (
          <button
            type="button"
            class="m3-btn hero-action-btn"
            disabled={busy}
            onClick={onRefresh}
          >
            <IconRefresh className="dp-ico-sm" />
            <span>{t("action.refresh")}</span>
          </button>
        )}
      </div>
    </section>
  );
}
