import { createContext, type ComponentChildren } from "preact";
import { useContext, useId, useState } from "preact/hooks";
import type { TranslateFn } from "../../i18n";
import { readSetting, type PathOf, type SwitchItem } from "../../settings";
import type { DepurateConfig, StatusResponse } from "../../types";
import { parseCount } from "../../utils";
import { BottomSheet } from "../BottomSheet";
import { IconCheck } from "../Icons";
import { SwitchRow } from "../SwitchRow";

/** What every sheet needs, so it isn't passed through each control by hand. */
export interface SheetEnv {
  config: DepurateConfig;
  status: StatusResponse;
  busy: boolean;
  t: TranslateFn;
  set: (path: string, value: unknown) => void;
  close: () => void;
}

export const SheetContext = createContext<SheetEnv>(null as unknown as SheetEnv);
export const useSheet = () => useContext(SheetContext);

export function Sheet(props: { title: string; subtitle?: string; children: ComponentChildren }) {
  const { t, close } = useSheet();
  return (
    <BottomSheet open title={t(props.title)} subtitle={props.subtitle} closeLabel={t("action.close")} onClose={close}>
      {props.children}
    </BottomSheet>
  );
}

/** A list of switches, and other rows below them if there are any. */
export function Switches({ items, children }: { items: readonly SwitchItem[]; children?: ComponentChildren }) {
  const { config, busy, t, set } = useSheet();
  return (
    <div class="seg-list">
      {items.map(([path, title, subtitle]) => (
        <SwitchRow
          key={path}
          title={t(title)}
          subtitle={subtitle && t(subtitle)}
          checked={readSetting<boolean>(config, path)}
          disabled={busy}
          onChange={(on) => set(path, on)}
        />
      ))}
      {children}
    </div>
  );
}

export function Section({ title, children }: { title: string; children: ComponentChildren }) {
  return (
    <div>
      <span class="sheet-field-lbl">{title}</span>
      {children}
    </div>
  );
}

export interface Option<T> {
  value: T;
  label: string;
}

/** Options whose labels are the translations of `prefix` + value. */
export const named = <T extends string>(t: TranslateFn, prefix: string, values: readonly T[]): Option<T>[] =>
  values.map((value) => ({ value, label: t(prefix + value) }));

/** Number options where 0 means "off" and has a name of its own. */
export const numbered = (off: string, values: readonly number[], show: (n: number) => string = String) =>
  values.map((value) => ({ value, label: value === 0 ? off : show(value) }));

interface ChoiceProps<T> {
  label: string;
  /** The input this label belongs to, when there is one below the buttons. */
  labelFor?: string;
  options: Option<T>[];
  value: T | undefined;
  look?: "chips" | "connected";
  onSelect: (value: T) => void;
  children?: ComponentChildren;
}

/** One of a few options, as a row of buttons. */
export function Choice<T extends string | number>(props: ChoiceProps<T>) {
  const { label, labelFor, options, value, look = "chips", onSelect, children } = props;
  const { busy } = useSheet();
  const connected = look === "connected";
  const group = connected ? `conn-group${options.length === 4 ? " is-quad" : ""}` : "preset-chips";
  return (
    <div>
      {labelFor ? (
        <label class="sheet-field-lbl" for={labelFor}>
          {label}
        </label>
      ) : (
        <span class="sheet-field-lbl">{label}</span>
      )}
      <div class={group} role="group" aria-label={label}>
        {options.map((option) => {
          const selected = option.value === value;
          const isNumber = typeof option.value === "number" && option.value !== 0;
          return (
            <button
              key={option.value}
              type="button"
              class={`${connected ? "conn-btn" : "chip-btn"}${selected ? " selected" : ""}`}
              aria-pressed={selected}
              disabled={busy}
              onClick={() => onSelect(option.value)}
            >
              {isNumber ? <span class="mono">{option.label}</span> : option.label}
            </button>
          );
        })}
      </div>
      {children}
    </div>
  );
}

type ChoiceSettingProps<T> = Pick<ChoiceProps<T>, "label" | "options" | "look"> & { path: PathOf<T> };

export function ChoiceSetting<T extends string | number>({ path, ...choice }: ChoiceSettingProps<T>) {
  const { config, set } = useSheet();
  return <Choice {...choice} value={readSetting<T>(config, path)} onSelect={(value) => set(path, value)} />;
}

/** Text being typed, by field name, and what is wrong with it. */
export function useDraft<Name extends string>(initial: Record<Name, string>) {
  const [values, setValues] = useState(initial);
  const [error, setError] = useState("");
  return {
    values,
    error,
    fail: setError,
    edit(changes: Partial<Record<Name, string>>) {
      setValues((now) => ({ ...now, ...changes }));
      setError("");
    }
  };
}

type Draft<Name extends string> = ReturnType<typeof useDraft<Name>>;

interface TextInputProps<Name extends string> {
  draft: Draft<Name>;
  name: Name;
  id: string;
  type?: "text" | "number" | "password" | "url";
  mono?: boolean;
  max?: number;
  maxLength?: number;
  placeholder: string;
}

export function TextInput<Name extends string>(props: TextInputProps<Name>) {
  const { draft, name, type = "text", mono = true, ...input } = props;
  return (
    <div class="sheet-input-wrap">
      <input
        {...input}
        type={type}
        min={type === "number" ? 0 : undefined}
        autoComplete={type === "password" ? "off" : undefined}
        class={`expressive-input${mono ? " mono" : ""}`}
        value={draft.values[name]}
        aria-invalid={draft.error ? "true" : undefined}
        onInput={(e) => draft.edit({ [name]: e.currentTarget.value } as Partial<Record<Name, string>>)}
      />
    </div>
  );
}

export function LabeledInput<Name extends string>({ label, ...input }: Omit<TextInputProps<Name>, "id"> & { label: string }) {
  const id = useId();
  return (
    <div>
      <label class="sheet-field-lbl" for={id}>
        {label}
      </label>
      <TextInput {...input} id={id} />
    </div>
  );
}

export function FieldError({ text }: { text: string }) {
  return text ? (
    <p class="field-error" role="alert">
      {text}
    </p>
  ) : null;
}

/** Calls `submit` in place of the browser's own form handling. */
export const onSubmit = (submit: () => void) => (e: Event) => {
  e.preventDefault();
  submit();
};

interface InlineFormProps extends Omit<TextInputProps<"text">, "id" | "name"> {
  label: string;
  /** For a field under a heading that already says what it is. */
  hideLabel?: boolean;
  /** Number of saved entries, shown next to the label. */
  count?: number;
  hint?: string;
  action: string;
  spaced?: boolean;
  onSubmit: (text: string) => void;
  children?: ComponentChildren;
}

/** One text field with its button. */
export function InlineForm(props: InlineFormProps) {
  const { label, hideLabel, count, hint, action, spaced, onSubmit: submit, children, ...input } = props;
  const { busy } = useSheet();
  const id = useId();
  const heading = (
    <label class={hideLabel ? "sr-only" : "sheet-field-lbl"} for={id}>
      {label}
    </label>
  );
  return (
    <form
      noValidate
      onSubmit={onSubmit(() => submit(input.draft.values.text.trim()))}
      style={spaced ? { marginTop: "8px" } : undefined}
    >
      {count === undefined ? (
        heading
      ) : (
        <div class="diag-line">
          {heading}
          {count > 0 ? <span class="row-value mono">{count}</span> : null}
        </div>
      )}
      {hint ? <p class="field-hint">{hint}</p> : null}
      <div class="inline-add-form">
        <TextInput {...input} id={id} name="text" />
        <button type="submit" class="m3-btn m3-btn-tonal-accent" disabled={busy}>
          {action}
        </button>
      </div>
      <FieldError text={input.draft.error} />
      {children}
    </form>
  );
}

interface NumberSettingProps {
  path: PathOf<number>;
  label: string;
  options: Option<number>[];
  max: number;
  placeholder: string;
  invalid: string;
  /** Whether an empty field is a mistake instead of 0. */
  required?: boolean;
}

/** A number with common values as buttons and a field for any other. */
export function NumberSetting(props: NumberSettingProps) {
  const { path, label, options, max, placeholder, invalid, required = false } = props;
  const { config, t, set } = useSheet();
  const value = readSetting<number>(config, path);
  const textOf = (n: number) => (n > 0 ? String(n) : "");
  const draft = useDraft({ text: textOf(value) });
  const save = (n: number) => {
    draft.edit({ text: textOf(n) });
    set(path, n);
  };
  return (
    <Choice label={label} options={options} value={value} onSelect={save}>
      <InlineForm
        draft={draft}
        label={label}
        hideLabel
        spaced
        type="number"
        max={max}
        placeholder={placeholder}
        action={t("action.save")}
        onSubmit={(text) => {
          const n = required && !text ? null : parseCount(text, max);
          if (n === null) draft.fail(invalid);
          else save(n);
        }}
      />
    </Choice>
  );
}

interface RadioListProps<T> {
  label: string;
  options: (Option<T> & { sub?: string })[];
  value: T;
  disabled?: boolean;
  onSelect: (value: T) => void;
  /** After a tap, but not after moving with the arrow keys. */
  onTap?: () => void;
}

export function RadioList<T extends string>({ label, options, value, disabled, onSelect, onTap }: RadioListProps<T>) {
  const move = (e: KeyboardEvent) => {
    const step = { ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1 }[e.key];
    if (!step) return;
    e.preventDefault();
    const now = Math.max(0, options.findIndex((option) => option.value === value));
    onSelect(options[(now + step + options.length) % options.length].value);
  };
  return (
    <div class="seg-list" role="radiogroup" aria-label={label} onKeyDown={move}>
      {options.map((option) => (
        <MarkRow
          key={option.value}
          kind="radio"
          title={option.label}
          sub={option.sub}
          checked={option.value === value}
          disabled={disabled}
          onClick={() => {
            onSelect(option.value);
            onTap?.();
          }}
        />
      ))}
    </div>
  );
}

interface MarkRowProps {
  kind: "radio" | "checkbox";
  title: string;
  sub?: string;
  checked: boolean;
  disabled?: boolean;
  onClick: () => void;
}

/** A row with a check mark at its end. */
export function MarkRow({ kind, title, sub, checked, disabled, onClick }: MarkRowProps) {
  return (
    <button
      type="button"
      role={kind}
      tabIndex={kind === "checkbox" ? undefined : checked ? 0 : -1}
      aria-checked={checked}
      class="seg-row clickable"
      disabled={disabled}
      onClick={onClick}
    >
      <span class="row-body">
        <span class="row-title">{title}</span>
        {sub ? <span class="row-sub">{sub}</span> : null}
      </span>
      <span class={`${kind === "radio" ? "radio-mark" : "check-box"}${checked ? " on" : ""}`} aria-hidden="true">
        {checked ? <IconCheck className="dp-ico-sm" /> : null}
      </span>
    </button>
  );
}

/** A downloaded list: how many entries it has and a button that updates it. */
export function ListUpdate(props: { label: string; entries: number; updating: boolean; onUpdate: () => void }) {
  const { busy, t } = useSheet();
  return (
    <div class="auto-bar" style={{ marginTop: "8px" }}>
      <div class="row-body">
        <span class="row-sub">{props.label}</span>
        <span class="row-title mono">{props.entries.toLocaleString()}</span>
      </div>
      <button
        type="button"
        class="m3-btn m3-btn-tonal-accent"
        disabled={busy || props.updating}
        aria-busy={props.updating}
        onClick={props.onUpdate}
      >
        {props.updating ? t("smart.ai_updating") : t("smart.ai_update")}
      </button>
    </div>
  );
}

interface ButtonProps {
  look: "filled" | "tonal" | "tonal-accent" | "danger";
  disabled?: boolean;
  /** Without this, the button submits its form. */
  onClick?: () => void;
  children: ComponentChildren;
}

export function Button({ look, disabled = false, onClick, children }: ButtonProps) {
  const { busy } = useSheet();
  return (
    <button
      type={onClick ? "button" : "submit"}
      class={`m3-btn m3-btn-${look}`}
      disabled={busy || disabled}
      onClick={onClick}
    >
      {children}
    </button>
  );
}

export function Actions({ children }: { children: ComponentChildren }) {
  return (
    <div class="sheet-actions" style={{ marginTop: "8px" }}>
      {children}
    </div>
  );
}

export const Divider = () => <div class="linked-divider" aria-hidden="true" />;
