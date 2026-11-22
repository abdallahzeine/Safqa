import { Fragment, type ReactNode } from 'react';
import { useAuth } from '../auth/AuthContext';
import {
  Banknote,
  ChartColumn,
  HandCoins,
  Menu,
  Package,
  PanelLeftClose,
  ReceiptText,
  Settings,
  ShoppingCart,
  Users,
  Vault,
  type LucideIcon,
} from 'lucide-react';
import { useLanguage } from '../i18n/useLanguage';
import { NAV_GROUP_ORDER, NAV_GROUPS, PAGE_IDS, type PageId } from '../i18n/types';
import { formatDate } from '../utils/format';

interface LayoutProps {
  activePage: PageId;
  onNavigate: (page: PageId) => void;
  shopName: string;
  children: ReactNode;
}

const PAGE_ICONS: Record<PageId, LucideIcon> = {
  sales: ShoppingCart,
  products: Package,
  history: ReceiptText,
  register: Vault,
  debts: HandCoins,
  payments: Banknote,
  reports: ChartColumn,
  users: Users,
  settings: Settings,
};

function PageIcon({ page }: { page: PageId }) {
  const Icon = PAGE_ICONS[page];
  return <Icon aria-hidden="true" className="size-5 shrink-0" />;
}

export default function Layout({ activePage, onNavigate, shopName, children }: LayoutProps) {
  const { t, lang, dir, toggleLanguage } = useLanguage();
  const { user, isAdmin, logout } = useAuth();
  const today = formatDate(new Date().toISOString(), lang);
  const brandInitial = shopName.trim().charAt(0) || t.appName.charAt(0);
  const tooltipSide =
    dir === 'rtl' ? 'is-drawer-close:tooltip-left' : 'is-drawer-close:tooltip-right';

  const handleNavigate = (page: PageId) => {
    onNavigate(page);
    if (window.matchMedia('(min-width: 1024px)').matches) return;
    const toggle = document.getElementById('safqa-drawer') as HTMLInputElement | null;
    if (toggle) toggle.checked = false;
  };

  return (
    <div className="drawer lg:drawer-open">
      <input id="safqa-drawer" type="checkbox" className="drawer-toggle" />
      <div className="drawer-content flex min-h-screen flex-col">
        <div className="navbar bg-base-200 px-4">
          <div className="navbar-start gap-3">
            <label
              htmlFor="safqa-drawer"
              aria-label={t.shell.openMenu}
              className="btn btn-ghost btn-square drawer-button lg:hidden"
            >
              <Menu className="size-6" />
            </label>
            <span className="text-lg font-bold">{t.nav[activePage]}</span>
          </div>
          <div className="navbar-end gap-3">
            <span className="hidden text-sm opacity-70 md:inline">{today}</span>
            <span className="hidden text-sm opacity-70 sm:inline">
              {user ? `${user.username} (${user.role})` : t.shell.loggedInAsAdmin}
            </span>
            <button type="button" className="btn btn-sm" onClick={toggleLanguage}>
              {lang === 'ar' ? t.shell.switchToEnglish : t.shell.switchToArabic}
            </button>
            <button type="button" className="btn btn-sm btn-ghost" onClick={() => void logout()}>
              {t.auth.logout}
            </button>
          </div>
        </div>
        <main className="w-full max-w-none flex-1 p-4 pb-8 lg:p-6 lg:pb-10">{children}</main>
      </div>
      <div className="drawer-side is-drawer-close:overflow-visible">
        <label
          htmlFor="safqa-drawer"
          aria-label={t.shell.closeSidebar}
          className="drawer-overlay"
        ></label>
        <div className="bg-base-200 flex min-h-full flex-col transition-[width] duration-200 is-drawer-close:w-16 is-drawer-open:w-72">
          <div className="flex items-center gap-3 p-4 is-drawer-close:justify-center is-drawer-close:gap-0 is-drawer-close:px-2">
            <div className="avatar avatar-placeholder">
              <div className="bg-primary text-primary-content w-12 rounded-box">
                <span className="text-xl font-bold">{brandInitial}</span>
              </div>
            </div>
            <div className="is-drawer-close:hidden">
              <div className="text-lg font-bold leading-tight">{shopName}</div>
              <div className="text-xs opacity-60">POS</div>
            </div>
          </div>
          <ul className="menu w-full grow gap-2 p-3">
            {NAV_GROUP_ORDER.map((group) => (
              <Fragment key={group}>
                <li className="is-drawer-close:hidden">
                  <h2 className="menu-title">{t.navGroups[group]}</h2>
                </li>
                {PAGE_IDS.filter((page) => NAV_GROUPS[page] === group)
                  .filter((page) => page !== 'users' || isAdmin)
                  .map((page) => (
                  <li key={page}>
                    <button
                      type="button"
                      title={t.nav[page]}
                      aria-label={t.nav[page]}
                      aria-current={page === activePage ? 'page' : undefined}
                      data-tip={t.nav[page]}
                      className={`${page === activePage ? 'menu-active' : ''} is-drawer-close:tooltip ${tooltipSide} is-drawer-close:justify-center`}
                      onClick={() => handleNavigate(page)}
                    >
                      <PageIcon page={page} />
                      <span className="truncate is-drawer-close:hidden">{t.nav[page]}</span>
                    </button>
                  </li>
                ))}
              </Fragment>
            ))}
          </ul>
          <div
            className={`mt-auto hidden p-3 lg:block ${tooltipSide} is-drawer-close:tooltip is-drawer-close:text-center`}
            data-tip={t.shell.menuTitle}
          >
            <label
              htmlFor="safqa-drawer"
              aria-label={t.shell.menuTitle}
              className="btn btn-ghost btn-circle btn-sm drawer-button flex w-full is-drawer-close:mx-auto is-drawer-close:w-10"
            >
              <PanelLeftClose
                aria-hidden="true"
                className="size-5 transition-transform duration-200 is-drawer-close:rotate-y-180"
              />
            </label>
          </div>
        </div>
      </div>
    </div>
  );
}
