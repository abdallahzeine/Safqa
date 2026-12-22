import { useCallback, useState } from 'react';
import { api } from '../api/client';
import type { DocumentRequest } from '../api/contracts';
import { useAuth } from '../auth/AuthContext';
import BackupPanel from '../components/BackupPanel';
import PrintWarning from '../components/PrintWarning';
import RecoveryCodePanel from '../components/RecoveryCodePanel';
import { useDocumentPrint, type PrinterSettingsLink } from '../components/useDocumentPrint';
import { Async, Button, ErrorAlert, Field, Modal, Panel } from '../components/ui';
import { useLoad } from '../hooks';
import { useFormat } from '../i18n/useFormat';
import { useLanguage } from '../i18n/useLanguage';
import { useShopSettings } from '../settings/ShopSettingsProvider';
import { dayEndChoices, minutesWhenOn, settingsChanges, timeZoneChoices, type ShopSettings } from '../settings/shopSettings';
import { currencyNeedsConfirm } from '../utils/currencyNeedsConfirm';
import { parseWholeNumber } from '../utils/digits';
import { countSales } from '../settings/countSales';

// The Save button sits in the bar at the bottom of the page, outside the form element, and points at it by this id.
const FORM_ID = 'settings-form';

// The most characters Rust saves for the receipt header or footer.
const RECEIPT_TEXT_MAX = 2000;

// Outer spaces never count. (Only fields the owner edited are cleaned, so an untouched form is never "changed".)
function cleanEdits(edits: Partial<ShopSettings>): Partial<ShopSettings> {
  const clean = { ...edits };
  if (clean.shopName !== undefined) clean.shopName = clean.shopName.trim();
  if (clean.currency !== undefined) clean.currency = clean.currency.trim().toUpperCase();
  if (clean.receiptHeader !== undefined) clean.receiptHeader = clean.receiptHeader.trim();
  if (clean.receiptFooter !== undefined) clean.receiptFooter = clean.receiptFooter.trim();
  return clean;
}

export default function SettingsPage({ openPrinterSettings }: PrinterSettingsLink) {
  const { t, setLanguage } = useLanguage();
  const { formatError } = useFormat();
  const { isAdmin } = useAuth();
  const { settings, loaded, failed, reload } = useShopSettings();
  const printing = useDocumentPrint();
  const fetchPrinters = useCallback(() => isAdmin ? api.printersList() : Promise.resolve([]), [isAdmin]);
  const printers = useLoad(fetchPrinters, []);
  const testInput: DocumentRequest = { kind: 'test' };
  // What the owner changed since the last load. The form is the saved settings plus these.
  const [edits, setEdits] = useState<Partial<ShopSettings>>({});
  const [idleText, setIdleText] = useState<string | null>(null);
  // The minutes the box held when the automatic lock was switched off.
  const [minutesBefore, setMinutesBefore] = useState<number | null>(null);
  const [saving, setSaving] = useState(false);
  // True while the "change the currency?" question is open.
  const [askCurrency, setAskCurrency] = useState(false);
  // What went wrong: a field left empty shows at that field; Rust's refusal shows in the Save bar, beside the button that was pressed.
  const [emptyFields, setEmptyFields] = useState<{ shopName?: true; currency?: true; idleLockMinutes?: true }>({});
  const [saveError, setSaveError] = useState<string | null>(null);

  const form: ShopSettings = { ...settings, ...edits };
  const changes = settingsChanges(settings, { ...settings, ...cleanEdits(edits) });
  const hasChanges = Object.keys(changes).length > 0;
  const printerChanged = changes.printer_name !== undefined || changes.paper_width !== undefined;
  const lockOn = form.idleLockMinutes !== 0;
  const edit = (change: Partial<ShopSettings>) => {
    setEmptyFields({});
    setEdits((prev) => ({ ...prev, ...change }));
  };

  function switchIdleLock(on: boolean) {
    setIdleText(null);
    if (!on) setMinutesBefore(form.idleLockMinutes);
    edit({ idleLockMinutes: on ? minutesWhenOn(minutesBefore, settings.idleLockMinutes) : 0 });
  }

  // The bar going away is the owner's confirmation that it worked.
  async function save() {
    setSaving(true);
    setSaveError(null);
    try {
      await api.saveSettings(changes);
      await reload();
      setEdits({});
      setIdleText(null);
      // This PC follows the language that was just saved.
      if (changes.language !== undefined) setLanguage(changes.language);
    } catch (err) {
      setSaveError(formatError(err));
    } finally {
      setSaving(false);
    }
  }

  async function handleSave(event: React.FormEvent) {
    event.preventDefault();
    if (!isAdmin || !hasChanges || saving) return;
    setSaveError(null);
    const idleInvalid = changes.idle_lock_minutes !== undefined && !/^(?:[1-5]?\d|60)$/.test(changes.idle_lock_minutes);
    if (changes.shop_name === '' || changes.currency === '' || idleInvalid) {
      setEmptyFields({
        ...(changes.shop_name === '' ? { shopName: true as const } : {}),
        ...(changes.currency === '' ? { currency: true as const } : {}),
        ...(idleInvalid ? { idleLockMinutes: true as const } : {}),
      });
      return;
    }
    if (changes.currency !== undefined) {
      setSaving(true);
      const salesCount = await countSales();
      setSaving(false);
      if (currencyNeedsConfirm(settings.currency, changes.currency, salesCount)) {
        setAskCurrency(true);
        return;
      }
    }
    await save();
  }

  async function handleConfirmCurrency() {
    setAskCurrency(false);
    await save();
  }

  return (
    <div className="flex flex-col gap-6">
      <div className="flex w-full max-w-4xl flex-col gap-6">
      <PrintWarning printing={printing} openPrinterSettings={openPrinterSettings} retryDisabled={saving || printerChanged} />
      {!isAdmin && (
        <div role="status" className="alert alert-info alert-soft">
          <span>{t.settingsPage.ownerOnly}</span>
        </div>
      )}
      <Async
        loading={!loaded && !failed}
        error={!loaded && failed ? t.settingsPage.loadFailed : null}
        onRetry={() => void reload()}
        rows={4}
      >
        <form id={FORM_ID} noValidate onSubmit={handleSave} className="flex flex-col gap-6">
          <fieldset disabled={!isAdmin} className="fieldset flex min-w-0 flex-col gap-6 py-0 text-base">
          <Panel title={t.settingsPage.shopTitle}>
            <div className="grid gap-4 sm:grid-cols-2 lg:grid-cols-3">
              <Field label={t.forms.shopName} hint={emptyFields.shopName && <span className="text-error">{t.messages.fieldRequired}</span>}>
                <input
                  type="text"
                  className={`input w-full ${emptyFields.shopName ? 'input-error' : ''}`}
                  value={form.shopName}
                  onChange={(e) => edit({ shopName: e.target.value })}
                  maxLength={100}
                  aria-invalid={emptyFields.shopName === true}
                />
              </Field>
              <Field label={t.settingsPage.languageLabel}>
                <select className="select w-full" value={form.language} onChange={(e) => edit({ language: e.target.value === 'en' ? 'en' : 'ar' })}>
                  <option value="ar">{t.shell.switchToArabic}</option>
                  <option value="en">{t.shell.switchToEnglish}</option>
                </select>
              </Field>
              <Field label={t.forms.currency} hint={emptyFields.currency && <span className="text-error">{t.messages.fieldRequired}</span>}>
                <input
                  type="text"
                  className={`input w-full font-mono uppercase ${emptyFields.currency ? 'input-error' : ''}`}
                  value={form.currency}
                  onChange={(e) => edit({ currency: e.target.value })}
                  placeholder="SYP"
                  maxLength={10}
                  aria-invalid={emptyFields.currency === true}
                />
              </Field>
            </div>
          </Panel>

          <Panel title={t.receipt.title}>
            <div className="grid gap-4 sm:grid-cols-2">
              {/* A few lines (address, phone, return policy): Rust keeps the line breaks, up to 2000 characters, and the receipt prints each line. */}
              <Field label={t.forms.receiptHeader}>
                <textarea
                  className="textarea w-full"
                  aria-label={t.forms.receiptHeader}
                  rows={3}
                  value={form.receiptHeader}
                  onChange={(e) => edit({ receiptHeader: e.target.value })}
                  maxLength={RECEIPT_TEXT_MAX}
                />
              </Field>
              <Field label={t.forms.receiptFooter}>
                <textarea
                  className="textarea w-full"
                  aria-label={t.forms.receiptFooter}
                  rows={3}
                  value={form.receiptFooter}
                  onChange={(e) => edit({ receiptFooter: e.target.value })}
                  maxLength={RECEIPT_TEXT_MAX}
                />
              </Field>
            </div>
          </Panel>

          {isAdmin && (
            <Panel title={t.settingsPage.idleTitle}>
              <label className="label gap-3 py-2 text-base-content">
                <input type="checkbox" className="toggle" aria-label={t.settingsPage.idleSwitch} checked={lockOn}
                  onChange={(e) => switchIdleLock(e.target.checked)} />
                {t.settingsPage.idleSwitch}
              </label>
              {lockOn ? (
                <Field
                  label={t.settingsPage.idleLabel}
                  hint={<span className={emptyFields.idleLockMinutes ? 'text-error' : undefined}>{t.settingsPage.idleHint}</span>}
                >
                  <input
                    type="text"
                    inputMode="numeric"
                    dir="ltr"
                    className={`input w-full sm:max-w-32 ${emptyFields.idleLockMinutes ? 'input-error' : ''}`}
                    value={idleText ?? (Number.isNaN(form.idleLockMinutes) ? '' : String(form.idleLockMinutes))}
                    onChange={(e) => {
                      const raw = e.target.value;
                      setIdleText(raw);
                      // Off is the switch's job: a typed 0 is a wrong number here.
                      edit({ idleLockMinutes: parseWholeNumber(raw) || Number.NaN });
                    }}
                    aria-invalid={emptyFields.idleLockMinutes === true}
                  />
                </Field>
              ) : (
                <p className="text-sm text-warning">{t.settingsPage.idleOffWarning}</p>
              )}
            </Panel>
          )}

          {isAdmin && (
            <Panel title={t.settingsPage.timeTitle}>
              <div className="grid gap-4 sm:grid-cols-2">
                <Field className="min-w-0" label={t.settingsPage.timeZoneLabel} hint={<span className="whitespace-normal">{t.settingsPage.timeZoneHint}</span>}>
                  <select className="select w-full" aria-label={t.settingsPage.timeZoneLabel}
                    value={form.timeZone} onChange={(e) => edit({ timeZone: e.target.value })}>
                    {timeZoneChoices(form.timeZone).map((zone) => <option key={zone} value={zone}>{zone}</option>)}
                  </select>
                </Field>
                <Field className="min-w-0" label={t.settingsPage.dayEndsLabel} hint={<span className="whitespace-normal">{t.settingsPage.dayEndsHint}</span>}>
                  <select className="select w-full" aria-label={t.settingsPage.dayEndsLabel}
                    value={form.dayEndsAt} onChange={(e) => edit({ dayEndsAt: e.target.value })}>
                    {dayEndChoices(form.dayEndsAt).map((time) => <option key={time} value={time}>{time}</option>)}
                  </select>
                </Field>
              </div>
            </Panel>
          )}

          {isAdmin && (
            <div id="printer-settings">
              <Panel title={t.settingsPage.printTitle}>
                {printers.error && <ErrorAlert message={printers.error} onRetry={() => void printers.reload()} />}
                <div className="grid gap-4 sm:grid-cols-2">
                  <Field label={t.printing.printer}>
                    <select className="select w-full" aria-label={t.printing.printer} aria-busy={printers.loading}
                      value={form.printerName} onChange={(e) => edit({ printerName: e.target.value })}>
                      <option value="">{t.printing.windowsDefault}</option>
                      {form.printerName !== '' && !printers.data.some(({ name }) => name === form.printerName) && (
                        <option value={form.printerName}>{form.printerName}</option>
                      )}
                      {printers.data.map(({ name }) => <option key={name} value={name}>{name}</option>)}
                    </select>
                  </Field>
                  <Field label={t.printing.paperWidth}>
                    <select className="select w-full" aria-label={t.printing.paperWidth} value={form.paperWidth}
                      onChange={(e) => edit({ paperWidth: e.target.value === '58' ? '58' : '80' })}>
                      <option value="58">{t.printing.width58}</option>
                      <option value="80">{t.printing.width80}</option>
                    </select>
                  </Field>
                </div>
                <label className="label gap-3 py-2 text-base-content">
                  <input type="checkbox" className="toggle" checked={form.autoPrint} onChange={(e) => edit({ autoPrint: e.target.checked })} />
                  {t.forms.autoPrint}
                </label>
                <div className="flex flex-wrap items-center gap-3">
                  <Button loading={printing.isPrinting(testInput)} disabled={saving || printerChanged}
                    onClick={() => void printing.print(testInput)}>
                    {t.printing.test}
                  </Button>
                  {printerChanged && <p className="text-sm text-base-content/70">{t.printing.saveBeforeTest}</p>}
                </div>
              </Panel>
            </div>
          )}
          </fieldset>
        </form>
      </Async>

      {isAdmin && <RecoveryCodePanel />}

      {isAdmin && <BackupPanel />}
      </div>

      {isAdmin && hasChanges && (
        <div className="navbar sticky bottom-0 z-10 -mx-4 -mb-8 w-auto flex-wrap justify-end gap-3 border-t border-base-300 bg-base-100 px-4 shadow-lg lg:-mx-6 lg:-mb-10 lg:px-6">
          {saveError !== null ? (
            <span role="alert" className="me-auto text-sm text-error">{saveError}</span>
          ) : (
            <span className="me-auto text-sm">{t.settingsPage.unsaved}</span>
          )}
          <Button
            disabled={saving}
            onClick={() => {
              setEdits({});
              setIdleText(null);
              setEmptyFields({});
              setSaveError(null);
            }}
          >
            {t.settingsPage.discard}
          </Button>
          <Button type="submit" form={FORM_ID} className="btn-primary" loading={saving}>
            {t.common.save}
          </Button>
        </div>
      )}

      {askCurrency && (
        <Modal
          title={t.settingsPage.currencyTitle}
          onClose={() => setAskCurrency(false)}
          className="max-w-md"
          actions={
            <>
              <button type="button" className="btn btn-sm" onClick={() => setAskCurrency(false)}>
                {t.common.cancel}
              </button>
              <Button className="btn-primary btn-sm" onClick={() => void handleConfirmCurrency()}>
                {t.settingsPage.currencyConfirm}
              </Button>
            </>
          }
        >
          <p className="py-2">{t.settingsPage.currencyWarning}</p>
        </Modal>
      )}
    </div>
  );
}
