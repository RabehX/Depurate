import { useId, useState } from "preact/hooks";
import type { ComponentChildren } from "preact";
import { IconChevronDown } from "./Icons";

interface DisclosureProps {
  label: string;
  count?: number;
  defaultOpen?: boolean;
  children: ComponentChildren;
}

export function Disclosure({ label, count = 0, defaultOpen = false, children }: DisclosureProps) {
  const [open, setOpen] = useState(defaultOpen);
  const panelId = useId();

  return (
    <div class="disclosure">
      <button
        type="button"
        class={`disclosure-btn${open ? " open" : ""}`}
        aria-expanded={open}
        aria-controls={panelId}
        onClick={() => setOpen((prev) => !prev)}
      >
        <span class="disclosure-label">{label}</span>
        <span class="disclosure-meta">
          {count > 0 ? <span class="disclosure-count mono">{count}</span> : null}
          <IconChevronDown className={`dp-ico-sm disclosure-ico${open ? " open" : ""}`} />
        </span>
      </button>
      {open ? (
        <div id={panelId} class="disclosure-body">
          {children}
        </div>
      ) : null}
    </div>
  );
}
