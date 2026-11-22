import { useEffect, useRef, useState } from 'react';
import { api, apiErrorMessage } from '../api/client';
import { useAuth } from '../auth/AuthContext';
import { useToast } from '../components/Toast';
import { Async, Button, Field, Panel } from '../components/ui';
import { useLanguage } from '../i18n/useLanguage';

/** Settings: Shop, receipt, language, currency, auto-print. Paper width is intentionally ignored — browser print dialog handles it. */
export default function SettingsPage() {
  const { t, lang, setLanguage, setCurrency: setContextCurrency } = useLanguage();
  const { isAdmin } = useAuth();
  const { pushError, pushSuccess } = useToast();
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [currency, setCurrency] = useState('SYP');
  const [autoPrint, setAutoPrint] = useState(true);
  const [shopName, setShopName] = useState('');
  const [receiptHeader, setReceiptHeader] = useState('');
  const [receiptFooter, setReceiptFooter] = useState('');
  const [saving, setSaving] = useState(false);
  const saveFailedText = useRef(t.messages.saveFailed);
  useEffect(() => {
    saveFailedText.current = t.messages.saveFailed;
  }, [t.messages.saveFailed]);

  // Load once on mount. Language comes from the local UI preference, not the backend, so opening Settings never flips it.
  useEffect(() => {
    let live = true;
    api
      .listSettings()
      .then((page) => {
        if (!live) return;
        const map = Object.fromEntries(page.results.map((row) => [row.key, row.value]));
        setCurrency(map.currency ?? 'SYP');
        setAutoPrint((map.auto_print ?? '1') !== '0');
        setShopName(map.shop_name ?? '');
        setReceiptHeader(map.receipt_header ?? '');
        setReceiptFooter(map.receipt_footer ?? '');
        setLoading(false);
      })
      .catch((err: unknown) => {
        if (!live) return;
        const message = apiErrorMessage(err, saveFailedText.current);
        setLoadError(message);
        pushError(message);
        setLoading(false);
      });
    return () => {
      live = false;
    };
  }, [pushError]);

  async function handleSave(event: React.FormEvent) {
    event.preventDefault();
    setSaving(true);
    try {
      const cleanCurrency = currency.trim().toUpperCase() || 'SYP';
      await api.updateSetting('currency', cleanCurrency);
      setContextCurrency(cleanCurrency);
      await api.updateSetting('auto_print', autoPrint ? '1' : '0');
      await api.updateSetting('shop_name', shopName.trim());
      await api.updateSetting('receipt_header', receiptHeader.trim());
      await api.updateSetting('receipt_footer', receiptFooter.trim());
      await api.updateSetting('language', lang);
      pushSuccess(t.messages.changesSaved);
    } catch (err) {
      pushError(apiErrorMessage(err, t.messages.saveFailed));
    } finally {
      setSaving(false);
    }
  }

  return (
    <Async loading={loading} error={loadError} onRetry={() => window.location.reload()} rows={4}>
      <form onSubmit={handleSave} className="flex flex-col gap-6">
        <Panel title={t.forms.shopName}>
          <Field label={t.forms.shopName}>
            <input type="text" className="input w-full sm:max-w-xs" value={shopName} onChange={(e) => setShopName(e.target.value)} maxLength={100} />
          </Field>
        </Panel>

        <Panel title={t.settingsPage.languageLabel}>
          <Field label={t.settingsPage.languageLabel}>
            <select className="select w-full sm:max-w-xs" value={lang} onChange={(e) => setLanguage(e.target.value === 'en' ? 'en' : 'ar')}>
              <option value="ar">العربية</option>
              <option value="en">English</option>
            </select>
          </Field>
        </Panel>

        <Panel title={t.forms.currency}>
          <Field label={t.forms.currency}>
            <input
              type="text"
              className="input w-full font-mono uppercase sm:max-w-xs"
              value={currency}
              onChange={(e) => setCurrency(e.target.value)}
              placeholder="SYP"
              maxLength={10}
            />
          </Field>
        </Panel>

        <Panel title={t.receipt.title}>
          <div className="grid gap-4 sm:grid-cols-2">
            <Field label={t.forms.receiptHeader}>
              <input type="text" className="input w-full" value={receiptHeader} onChange={(e) => setReceiptHeader(e.target.value)} maxLength={200} />
            </Field>
            <Field label={t.forms.receiptFooter}>
              <input type="text" className="input w-full" value={receiptFooter} onChange={(e) => setReceiptFooter(e.target.value)} maxLength={200} />
            </Field>
          </div>
          <label className="label gap-3 py-2 text-base-content">
            <input type="checkbox" className="toggle" checked={autoPrint} onChange={(e) => setAutoPrint(e.target.checked)} />
            {t.forms.autoPrint}
          </label>
          <div className="card-actions items-center justify-end border-t border-base-300 pt-4">
            {!isAdmin && <span className="me-auto text-xs opacity-60">{t.messages.forbidden}</span>}
            <Button type="submit" className="btn-primary" loading={saving} disabled={!isAdmin}>
              {t.common.save}
            </Button>
          </div>
        </Panel>
      </form>
    </Async>
  );
}
