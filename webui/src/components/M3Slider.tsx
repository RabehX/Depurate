interface M3SliderProps {
  id: string;
  min: number;
  max: number;
  step?: number;
  value: number;
  disabled?: boolean;
  /** Draws a mark at every step, for sliders with a few fixed choices. */
  ticks?: boolean;
  /** Lowest and highest values that can be picked, when narrower than the drawn scale. */
  floor?: number;
  limit?: number;
  valueText?: string;
  describedBy?: string;
  onChange: (next: number) => void;
  /** Fires once when the drag or key press ends. */
  onCommit?: (next: number) => void;
}

export function M3Slider({
  id,
  min,
  max,
  step = 1,
  value,
  disabled = false,
  ticks = false,
  floor = min,
  limit = max,
  valueText,
  describedBy,
  onChange,
  onCommit
}: M3SliderProps) {
  const readLimited = (input: HTMLInputElement) => {
    const allowed = Math.max(floor, Math.min(limit, Number(input.value)));
    if (Number(input.value) !== allowed) input.value = String(allowed);
    return allowed;
  };
  const clamped = Math.max(min, Math.min(max, value));
  const pct = max > min ? ((clamped - min) / (max - min)) * 100 : 0;

  return (
    <div class={`m3-slider${disabled ? " disabled" : ""}`} style={{ "--pct": `${pct}%` }}>
      <div class="m3-slider-visual" aria-hidden="true">
        {pct > 0 ? (
          <div class="m3-slider-active" style={pct >= 100 ? { flex: "1 1 0" } : undefined} />
        ) : null}
        <div class="m3-slider-handle" />
        {pct < 100 ? (
          <div class="m3-slider-inactive">{ticks ? null : <span class="m3-slider-stop" />}</div>
        ) : null}
        {ticks ? (
          <div class="m3-slider-ticks">
            {Array.from({ length: Math.round((max - min) / step) + 1 }, (_, i) => {
              const at = ((i * step) / (max - min)) * 100;
              return at === pct ? null : (
                <span key={i} class={at < pct ? "passed" : undefined} style={{ insetInlineStart: `${at}%` }} />
              );
            })}
          </div>
        ) : null}
      </div>
      <input
        id={id}
        type="range"
        class="m3-slider-native"
        min={min}
        max={max}
        step={step}
        value={clamped}
        disabled={disabled}
        aria-valuetext={valueText}
        aria-describedby={describedBy}
        onChange={(e) => onCommit?.(readLimited(e.currentTarget as HTMLInputElement))}
        onInput={(e) => onChange(readLimited(e.currentTarget as HTMLInputElement))}
      />
    </div>
  );
}
