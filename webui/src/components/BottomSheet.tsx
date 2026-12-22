import { useCallback, useId, useLayoutEffect, useRef, useState } from "preact/hooks";
import type { ComponentChildren } from "preact";
import { IconClose } from "./Icons";

interface BottomSheetProps {
  open: boolean;
  title: string;
  subtitle?: string;
  closeLabel: string;
  onClose: () => void;
  children: ComponentChildren;
}

const FOCUSABLE_SELECTOR =
  'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

export function BottomSheet({
  open,
  title,
  subtitle,
  closeLabel,
  onClose,
  children
}: BottomSheetProps) {
  const titleId = useId();
  const panelRef = useRef<HTMLDivElement>(null);
  const openerRef = useRef<HTMLElement | null>(null);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;

  const [closing, setClosing] = useState(false);
  const closingRef = useRef(false);
  const [dragY, setDragY] = useState(0);
  const [dragging, setDragging] = useState(false);
  const [settling, setSettling] = useState(false);
  const dragStartY = useRef<number | null>(null);
  const dragDeltaY = useRef(0);
  const closeTimerRef = useRef<number | null>(null);

  const requestClose = useCallback(() => {
    if (closingRef.current) return;
    closingRef.current = true;
    setDragging(false);
    setSettling(false);
    setDragY(0);
    setClosing(true);
    if (closeTimerRef.current !== null) window.clearTimeout(closeTimerRef.current);
    closeTimerRef.current = window.setTimeout(() => {
      closingRef.current = false;
      setClosing(false);
      onCloseRef.current();
    }, 185);
  }, []);

  useLayoutEffect(() => {
    if (!open) return;
    closingRef.current = false;
    setClosing(false);
    setDragY(0);
    setDragging(false);
    setSettling(false);
    openerRef.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const panel = panelRef.current;

    const raf = window.requestAnimationFrame(() => {
      const first = panel?.querySelector<HTMLElement>(FOCUSABLE_SELECTOR);
      (first ?? panel)?.focus();
    });

    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        requestClose();
        return;
      }
      if (e.key !== "Tab" || !panel) return;
      const items = Array.from(panel.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR));
      if (items.length === 0) return;
      const first = items[0];
      const last = items[items.length - 1];
      if (e.shiftKey && document.activeElement === first) {
        e.preventDefault();
        last.focus();
      } else if (!e.shiftKey && document.activeElement === last) {
        e.preventDefault();
        first.focus();
      }
    };

    document.addEventListener("keydown", onKeyDown);
    return () => {
      window.cancelAnimationFrame(raf);
      if (closeTimerRef.current !== null) window.clearTimeout(closeTimerRef.current);
      closingRef.current = false;
      document.removeEventListener("keydown", onKeyDown);
      openerRef.current?.focus();
    };
  }, [open, requestClose]);

  const onHandlePointerDown = (e: PointerEvent) => {
    if (closing) return;
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    dragStartY.current = e.clientY;
    dragDeltaY.current = 0;
    setSettling(false);
    setDragging(true);
  };

  const onHandlePointerMove = (e: PointerEvent) => {
    if (dragStartY.current === null) return;
    const dy = Math.max(0, e.clientY - dragStartY.current);
    dragDeltaY.current = dy;
    setDragY(dy);
  };

  const onHandlePointerUp = () => {
    if (dragStartY.current === null) return;
    const dy = dragDeltaY.current;
    dragStartY.current = null;
    dragDeltaY.current = 0;
    setDragging(false);
    if (dy > 96) {
      requestClose();
    } else {
      setSettling(true);
      setDragY(0);
    }
  };

  if (!open) return null;

  const panelClasses = [
    "sheet-panel",
    closing ? "closing" : "",
    dragging ? "dragging" : "",
    settling ? "settling" : ""
  ]
    .filter(Boolean)
    .join(" ");

  return (
    <div
      class={`sheet-overlay${closing ? " closing" : ""}`}
      onClick={(e) => {
        if (e.target === e.currentTarget) requestClose();
      }}
    >
      <div
        ref={panelRef}
        class={panelClasses}
        style={dragY > 0 ? { transform: `translateY(${dragY}px)` } : undefined}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        tabIndex={-1}
      >
        <div
          class="sheet-handle-wrap"
          aria-hidden="true"
          onPointerDown={onHandlePointerDown}
          onPointerMove={onHandlePointerMove}
          onPointerUp={onHandlePointerUp}
          onPointerCancel={onHandlePointerUp}
        >
          <span class="sheet-handle" />
        </div>
        <div class="sheet-top-bar">
          <div>
            <h2 id={titleId} class="sheet-title">
              {title}
            </h2>
            {subtitle ? <p class="sheet-sub">{subtitle}</p> : null}
          </div>
          <button
            type="button"
            class="m3-icon-btn ghost"
            aria-label={closeLabel}
            onClick={requestClose}
          >
            <IconClose className="dp-ico" />
          </button>
        </div>
        <div class="sheet-scroll">{children}</div>
      </div>
    </div>
  );
}
