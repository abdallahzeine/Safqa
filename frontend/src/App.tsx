import { useEffect, useEffectEvent, useState } from 'react';
import type { ComponentType } from 'react';
import type { PosUser } from './api/client';
import { subscribeToDailyBackupWarnings } from './api/dailyBackupWarnings';
import { AuthProvider, useAuth } from './auth/AuthContext';
import { bootScreen } from './auth/bootScreen';
import { useIdleLock } from './auth/useIdleLock';
import { CartProvider } from './cart/CartProvider';
import { BackupStatusProvider } from './components/BackupStatusProvider';
import { BannerProvider } from './components/Banner';
import Layout from './components/Layout';
import LockScreen from './components/LockScreen';
import { PendingProvider } from './components/PendingBanner';
import { ToastProvider } from './components/Toast';
import { useBanner } from './components/useBanner';
import { useToast } from './components/useToast';
import { updateWindowSize } from './config';
import { LanguageProvider } from './i18n/LanguageContext';
import type { PageId } from './i18n/types';
import { useLanguage } from './i18n/useLanguage';
import { ShopSettingsProvider, useShopSettings } from './settings/ShopSettingsProvider';
import type { CartDraftOwner } from './utils/cartPersistence';
import type { PageLinks } from './utils/pageLinks';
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

const PAGES: Record<PageId, ComponentType<PageLinks>> = {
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
  const { status, user, locked } = useAuth();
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
      return locked ? <LockScreen /> : <LoginPage forceChange />;
    case 'app': {
      // bootScreen only says 'app' for a ready shop with someone signed in.
      if (status.state !== 'ready' || user === null) return null;
      const owner: CartDraftOwner = { dataset_epoch: status.dataset_epoch, user_id: user.id };
      return <LoggedIn key={`${owner.dataset_epoch}:${owner.user_id}`} owner={owner} user={user} locked={locked} />;
    }
  }
}

/**
 * Keyed by data set and user, so the open page and the cart never carry over to the next user.
 * The idle lock covers it and keeps it mounted, so the same person finds their work as they left it.
 */
function LoggedIn({ owner, user, locked }: { owner: CartDraftOwner; user: PosUser; locked: boolean }) {
  const role = user.is_admin ? 'admin' : user.role;
  const [selectedPage, setSelectedPage] = useState(readSavedPage);
  const activePage = restorePage(selectedPage, role);
  const { settings } = useShopSettings();
  const { clear: clearBanners } = useBanner();
  const { notify } = useToast();
  const { t } = useLanguage();
  const Page = PAGES[activePage];
  const translations = useEffectEvent(() => t);
  const { lock } = useAuth();
  useIdleLock(settings.idleLockMinutes, !locked, lock);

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

  function openProducts() {
    clearBanners();
    setSelectedPage('products');
  }

  useEffect(() => {
    savePage(activePage);
  }, [activePage]);

  return (
    <>
      <div inert={locked} className="contents">
        <CartProvider owner={owner}>
          <PendingProvider>
            <BackupStatusProvider owner={role === 'admin'} page={activePage}>
              <Layout activePage={activePage} onNavigate={setSelectedPage} shopName={settings.shopName} username={user.username} role={role}>
                <Page openPrinterSettings={openPrinterSettings} openProducts={openProducts} />
              </Layout>
            </BackupStatusProvider>
          </PendingProvider>
        </CartProvider>
      </div>
      {locked && <LockScreen />}
    </>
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
