import { useEffect, useState } from 'react';
import type { ComponentType } from 'react';
import { api, getAuthToken } from './api/client';
import { AuthProvider, useAuth } from './auth/AuthContext';
import Layout from './components/Layout';
import { ToastProvider } from './components/Toast';
import { updateWindowSize } from './config';
import { LanguageProvider } from './i18n/LanguageContext';
import { useLanguage } from './i18n/useLanguage';
import type { PageId } from './i18n/types';
import { CartProvider, useCart } from './utils/cartStore';
import DebtsPage from './pages/DebtsPage';
import HistoryPage from './pages/HistoryPage';
import LoginPage from './pages/LoginPage';
import PaymentsPage from './pages/PaymentsPage';
import ProductsPage from './pages/ProductsPage';
import RegisterPage from './pages/RegisterPage';
import ReportsPage from './pages/ReportsPage';
import SalesPage from './pages/SalesPage';
import SettingsPage from './pages/SettingsPage';
import UsersPage from './pages/UsersPage';

const PAGES: Record<PageId, ComponentType> = {
  sales: SalesPage,
  products: ProductsPage,
  history: HistoryPage,
  register: RegisterPage,
  debts: DebtsPage,
  payments: PaymentsPage,
  reports: ReportsPage,
  users: UsersPage,
  settings: SettingsPage,
};

function Shell() {
  const { t } = useLanguage();
  const { user, loading } = useAuth();
  const [shopName, setShopName] = useState(t.appName);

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

  const loggedIn = !!user;
  const { clearCart } = useCart();
  // Logged out: the next user must not inherit the previous user's cart.
  useEffect(() => {
    if (!loading && !user) clearCart();
  }, [loading, user, clearCart]);
  useEffect(() => {
    if (!loggedIn) return;
    let live = true;
    api.shopName(t.appName).then((name) => {
      if (live) setShopName(name);
    });
    return () => {
      live = false;
    };
  }, [t.appName, loggedIn]);

  if (loading)
    return (
      <div className="mx-auto flex min-h-screen w-full max-w-sm flex-col justify-center p-4">
        <span className="loading loading-spinner loading-md" aria-label="loading" />
      </div>
    );

  if (!user || !getAuthToken()) return <LoginPage />;

  // Forced password-change gate survives refresh (backend flag is truth).
  if (user.mustChangePassword) return <LoginPage initialForceChange />;

  return <LoggedIn key={user.username} shopName={shopName} />;
}

/** Keyed by username so the open page and cart never carry over to the next user. */
function LoggedIn({ shopName }: { shopName: string }) {
  const [activePage, setActivePage] = useState<PageId>('sales');
  const Page = PAGES[activePage];
  return (
    <Layout activePage={activePage} onNavigate={setActivePage} shopName={shopName}>
      <Page />
    </Layout>
  );
}

export default function App() {
  return (
    <AuthProvider>
      <LanguageProvider>
        <CartProvider>
          <ToastProvider>
            <Shell />
          </ToastProvider>
        </CartProvider>
      </LanguageProvider>
    </AuthProvider>
  );
}
