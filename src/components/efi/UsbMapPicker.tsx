import { useEffect, useRef, useState } from 'react';
import { open } from '@tauri-apps/plugin-dialog';
import { api } from '../../bridge/api';
import { toAppError, type AppError } from '../../bridge/errors';
import type { UsbMapInfo } from '../../bridge/types';
import { useT } from '../../i18n';
import { useBuild } from '../../stores/build';
import { useHardware } from '../../stores/hardware';
import { ErrorPanel } from '../feedback/ErrorPanel';
import { Button } from '../ui/Button';

interface Props {
  map: UsbMapInfo | null;
  disabled: boolean;
  canImport: boolean;
  onChange: (map: UsbMapInfo | null) => void;
}

export function UsbMapPicker({ map, disabled, canImport, onChange }: Props) {
  const t = useT();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<AppError | null>(null);
  const mounted = useRef(false);
  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);

  const choose = async () => {
    const profile = useHardware.getState().profile;
    setBusy(true);
    setError(null);
    try {
      const path = await open({ directory: true, multiple: false, title: t('build.usbMap') });
      if (!path) return;
      const result = await api.importUsbMap(path);
      if (mounted.current && profile === useHardware.getState().profile && !useBuild.getState().building) {
        onChange(result);
      }
    } catch (err) {
      if (mounted.current) setError(toAppError(err));
    } finally {
      if (mounted.current) setBusy(false);
    }
  };

  return (
    <fieldset className="space-y-2">
      <legend className="text-sm font-medium">{t('build.usbMap')}</legend>
      <p className="text-sm text-fg-3">{map ? t('build.mapPorts', { ports: map.ports, controllers: map.controllers }) : t('build.usbMapHint')}</p>
      <div className="flex gap-2">
        {canImport && <Button variant="secondary" disabled={disabled} loading={busy} onClick={() => void choose()}>{t('build.importMap')}</Button>}
        {map && <Button variant="ghost" disabled={disabled || busy} onClick={() => { setError(null); onChange(null); }}>{t('common.remove')}</Button>}
      </div>
      {error && <ErrorPanel error={error} title={t('build.mapFailed')} compact />}
    </fieldset>
  );
}
