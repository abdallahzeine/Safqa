import { useEffect, useEffectEvent, useState } from 'react';
import type { ComponentType } from 'react';
import type { PosUser } from './api/client';
import { subscribeToDailyBackupWarnings } from './api/dailyBackupWarnings';
import { AuthProvider, useAuth } from './auth/AuthContext';
import { bootScreen } from './auth/bootScreen';
import { CartProvider } from './cart/CartProvider';
import { BannerProvider } from './components/Banner';
import Layout from './components/Layout';
import { PendingProvider } from './components/PendingBanner';
import { ToastProvider } from './components/Toast';
import { useBanner } from './components/useBanner';
import type { PrinterSettingsLink } from './components/useDocumentPrint';
import { useToast } from './components/useToast';
import { updateWindowSize } from './config';
import { LanguageProvider } from './i18n/LanguageContext';
import type { PageId } from './i18n/types';
import { useLanguage } from './i18n/useLanguage';
import { ShopSettingsProvider, useShopSettings } from './settings/ShopSettingsProvider';
import type { CartDraftOwner } from './utils/cartPersistence';
import { readSavedPage, savePage } from './utils/pageStorage';
import { restorePage } from './utils/restorePage';
import DebtsPage from './pages/DebtsPage';
import FailureLogPage from './pages/FailureLogPage';
import HistoryPage from './pages/HistoryPage';
import LoginPage from './pages/LoginPage';
import ProductsPage from './pages/ProductsPage';
import RecoveryPage from './pages/RecoveryPage';
import RegisterPage from './pages/RegisterPage';
import ReportsPage from './pages/ReportsPage';
import SalesPage from './pages/SalesPage';
import SettingsPage from './pages/SettingsPage';
import SetupPage from './pages/SetupPage';
import UsersPage from './pages/UsersPage';

const PAGES: Record<PageId, ComponentType<PrinterSettingsLink>> = {
  sales: SalesPage,
  products: ProductsPage,
  history: HistoryPage,
  register: RegisterPage,
  debts: DebtsPage,
  reports: ReportsPage,
  users: UsersPage,
  settings: SettingsPage,
  failureLog: FailureLogPage,
};

function Shell() {
  const { status, user } = useAuth();
  const { t } = useLanguage();

  // Remember last viewport size in safqa.ui (memory only — the browser
  // cannot resize the OS window).
  useEffect(() => {
    if (typeof window === 'undefined') return;
    updateWindowSize(window.innerWidth, window.innerHeight);
    let timer: number | undefined;
    const onResize = () => {
      window.clearTimeout(timer);
      timer = window.setTimeout(() => {
        updateWindowSize(window.innerWidth, window.innerHeight);
      }, 300);
    };
    window.addEventListener('resize', onResize);
    return () => {
      window.clearTimeout(timer);
      window.removeEventListener('resize', onResize);
    };
  }, []);

  // `status` is null only until the first app_status answer arrives.
  if (status === null)
    return (
      <div className="mx-auto flex min-h-screen w-full max-w-sm flex-col justify-center p-4">
        <span className="loading loading-spinner loading-md" aria-label={t.common.loading} />
      </div>
    );

  switch (bootScreen(status, user)) {
    case 'setup':
      return <SetupPage />;
    case 'recovery':
      return <RecoveryPage />;
    case 'login':
      return <LoginPage />;
    case 'force-change':
      return <LoginPage forceChange />;
    case 'app': {
      // bootScreen only says 'app' for a ready shop with someone signed in.
      if (status.state !== 'ready' || user === null) return null;
      const owner: CartDraftOwner = { dataset_epoch: status.dataset_epoch, user_id: user.id };
      return <LoggedIn key={`${owner.dataset_epoch}:${owner.user_id}`} owner={owner} user={user} />;
    }
  }
}

/** Keyed by data set and user, so the open page and the cart never carry over to the next user. */
function LoggedIn({ owner, user }: { owner: CartDraftOwner; user: PosUser }) {
  const role = user.is_admin ? 'admin' : user.role;
  const [selectedPage, setSelectedPage] = useState(readSavedPage);
  const activePage = restorePage(selectedPage, role);
  const { settings } = useShopSettings();
  const { clear: clearBanners } = useBanner();
  const { notify } = useToast();
  const { t } = useLanguage();
  const Page = PAGES[activePage];
  const translations = useEffectEvent(() => t);

  useEffect(() => subscribeToDailyBackupWarnings({
    translations: () => translations(),
    notify,
    navigate: (page) => {
      clearBanners();
      setSelectedPage(page);
    },
  }), [clearBanners, notify]);

  function openPrinterSettings() {
    if (activePage === 'settings') {
      document.getElementById('printer-settings')?.scrollIntoView({ block: 'start' });
    } else {
      clearBanners();
      setSelectedPage('settings');
    }
  }

  useEffect(() => {
    savePage(activePage);
  }, [activePage]);

  return (
    <CartProvider owner={owner}>
      <PendingProvider>
        <Layout activePage={activePage} onNavigate={setSelectedPage} shopName={settings.shopName} username={user.username} role={role}>
          <Page openPrinterSettings={openPrinterSettings} />
        </Layout>
      </PendingProvider>
    </CartProvider>
  );
}

export default function App() {
  return (
    <AuthProvider>
      <ShopSettingsProvider>
        <LanguageProvider>
          <ToastProvider>
            <BannerProvider>
              <Shell />
            </BannerProvider>
          </ToastProvider>
        </LanguageProvider>
      </ShopSettingsProvider>
    </AuthProvider>
  );
}
