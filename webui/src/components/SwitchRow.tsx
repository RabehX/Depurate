import { useId } from "preact/hooks";
import type { ComponentChildren } from "preact";
import { IconCheck, IconChevronRight } from "./Icons";

export type BadgeTone = "neutral" | "primary" | "danger";

interface SwitchRowProps {
  title: string;
  subtitle?: string;
  monoSubtitle?: boolean;
  leading?: ComponentChildren;
  badgeTone?: BadgeTone;
  checked: boolean;
  disabled?: boolean;
  onChange: (next: boolean) => void;
  onDetailClick?: () => void;
}

export function SwitchRow({
  title,
  subtitle,
  monoSubtitle = false,
  leading,
  badgeTone,
  checked,
  disabled = false,
  onChange,
  onDetailClick
}: SwitchRowProps) {
  const titleId = useId();
  const subId = useId();

  return (
    <div class="seg-row">
      <button
        type="button"
        class="row-main-btn"
        disabled={disabled}
        onClick={() => (onDetailClick ? onDetailClick() : onChange(!checked))}
      >
        {leading ? (
          badgeTone ? (
            <span class={`circle-badge badge-${badgeTone}`} aria-hidden="true">
              {leading}
            </span>
          ) : (
            <span class="row-ico" aria-hidden="true">
              {leading}
            </span>
          )
        ) : null}
        <span class="row-body">
          <span id={titleId} class="row-title">
            {title}
          </span>
          {subtitle ? (
            <span id={subId} class={`row-sub${monoSubtitle ? " mono" : ""}`}>
              {subtitle}
            </span>
          ) : null}
        </span>
      </button>

      {onDetailClick ? <span class="v-sep" aria-hidden="true" /> : null}

      <button
        type="button"
        role="switch"
        class={`m3-sw${checked ? " on" : ""}`}
        aria-checked={checked}
        aria-labelledby={titleId}
        aria-describedby={subtitle ? subId : undefined}
        disabled={disabled}
        onClick={() => onChange(!checked)}
      >
        <span class="m3-sw-track" aria-hidden="true">
          <span class="m3-sw-thumb">
            {checked ? <IconCheck className="dp-ico-sm" /> : null}
          </span>
        </span>
      </button>
    </div>
  );
}

interface ActionRowProps {
  title: string;
  subtitle?: string;
  value?: string;
  leading?: ComponentChildren;
  badgeTone?: BadgeTone;
  danger?: boolean;
  disabled?: boolean;
  onClick: () => void;
}

export function ActionRow({
  title,
  subtitle,
  value,
  leading,
  badgeTone,
  danger = false,
  disabled = false,
  onClick
}: ActionRowProps) {
  return (
    <button
      type="button"
      class="seg-row clickable"
      disabled={disabled}
      onClick={onClick}
    >
      {leading ? (
        badgeTone ? (
          <span class={`circle-badge badge-${badgeTone}`} aria-hidden="true">
            {leading}
          </span>
        ) : (
          <span class="circle-badge" aria-hidden="true">
            {leading}
          </span>
        )
      ) : null}
      <span class="row-body">
        <span class={`row-title${danger ? " danger-text" : ""}`}>{title}</span>
        {subtitle ? <span class="row-sub">{subtitle}</span> : null}
      </span>
      <span class="row-trailing">
        {value ? <span class="row-value">{value}</span> : null}
        <IconChevronRight className="dp-ico-sm row-chevron" />
      </span>
    </button>
  );
}
