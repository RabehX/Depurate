import { useState } from "preact/hooks";
import type { ComponentChildren } from "preact";
import { bridge } from "../../bridge";
import { errorText } from "../../utils";
import { Button, FieldError, Sheet, useSheet } from "./controls";

function Step({ title, sub, children }: { title: string; sub: string; children: ComponentChildren }) {
  return (
    <div class="auto-bar">
      <div class="row-body">
        <span class="row-title">{title}</span>
        <span class="row-sub">{sub}</span>
      </div>
      {children}
    </div>
  );
}

/** Two steps from a problem on the phone to an issue on GitHub. */
export function ReportSheet() {
  const { t } = useSheet();
  const [saving, setSaving] = useState(false);
  const [file, setFile] = useState("");
  const [error, setError] = useState("");

  const run = async (action: () => Promise<void>) => {
    setError("");
    try {
      await action();
    } catch (err) {
      setError(errorText(err));
    }
  };
  const save = async () => {
    setSaving(true);
    await run(async () => setFile(await bridge.saveReport()));
    setSaving(false);
  };
  return (
    <Sheet title="settings.report">
      <div class="auto-bars">
        <Step
          title={t("report.save_title")}
          sub={saving ? t("report.saving") : file ? t("report.saved", { file }) : t("report.save_sub")}
        >
          <Button look={file ? "tonal-accent" : "filled"} disabled={saving} onClick={() => void save()}>
            {t("action.save")}
          </Button>
        </Step>
        <Step title={t("report.issue_title")} sub={t("report.issue_sub")}>
          <Button look={file ? "filled" : "tonal-accent"} disabled={saving} onClick={() => void run(bridge.openIssue)}>
            {t("report.issue_open")}
          </Button>
        </Step>
      </div>
      <FieldError text={error} />
      <p class="preset-hint">{t("report.debug_hint")}</p>
    </Sheet>
  );
}
