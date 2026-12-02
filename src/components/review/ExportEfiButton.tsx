import { useState } from 'react';
import { FolderOutput } from 'lucide-react';
import { open } from '@tauri-apps/plugin-dialog';
import { api } from '../../bridge/api';
import { isCancellation, toAppError, type AppError } from '../../bridge/errors';
import type { BuildPlan } from '../../bridge/types';
import { useT, type MessageKey } from '../../i18n';
import { ErrorPanel } from '../feedback/ErrorPanel';
import { Banner } from '../ui/Banner';
import { Button, type ButtonVariant } from '../ui/Button';

/** Copies the built EFI folder to a folder the user picks (`export_efi`). */
export function ExportEfiButton({ efiPath, variant = 'secondary' }: { efiPath: string; variant?: ButtonVariant }) {
  return (
    <FolderExport
      variant={variant}
      label="export.button"
      picker="export.pick"
      doneLabel="export.done"
      failedLabel="export.failed"
      save={(dest) => api.exportEfi(efiPath, dest)}
    />
  );
}

export function BuildExports({ efiPath, driver }: { efiPath: string; driver: BuildPlan['externalGraphics'] }) {
  return (
    <div className="flex flex-wrap items-start gap-2">
      <ExportEfiButton efiPath={efiPath} />
      {driver && (
        <FolderExport
          key={driver}
          label="graphics.button"
          picker="graphics.pick"
          doneLabel="graphics.done"
          failedLabel="graphics.failed"
          save={(dest) => api.exportGraphicsPackages(driver, dest)}
        />
      )}
    </div>
  );
}

function FolderExport({ label, picker, doneLabel, failedLabel, save, variant = 'secondary' }: {
  label: MessageKey;
  picker: MessageKey;
  doneLabel: MessageKey;
  failedLabel: MessageKey;
  save: (destination: string) => Promise<string>;
  variant?: ButtonVariant;
}) {
  const t = useT();
  const [busy, setBusy] = useState(false);
  const [done, setDone] = useState<string | null>(null);
  const [error, setError] = useState<AppError | null>(null);

  const run = async () => {
    setBusy(true);
    setError(null);
    setDone(null);
    try {
      const destination = await open({ directory: true, multiple: false, title: t(picker) });
      if (typeof destination !== 'string') return;
      setDone(await save(destination));
    } catch (err) {
      const failure = toAppError(err);
      if (!isCancellation(failure)) setError(failure);
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="space-y-2">
      <Button variant={variant} icon={<FolderOutput />} onClick={() => void run()} loading={busy}>
        {t(label)}
      </Button>
      {done && <Banner tone="success">{t(doneLabel, { path: done })}</Banner>}
      {error && <ErrorPanel error={error} title={t(failedLabel)} compact />}
    </div>
  );
}
