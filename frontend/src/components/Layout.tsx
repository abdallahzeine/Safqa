import { Fragment, useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from 'react';
import type { PosUser } from '../api/client';
import { useAuth } from '../auth/AuthContext';
import {
  ChartColumn,
  ClipboardList,
  HandCoins,
  Lock,
  Menu,
  Package,
  ReceiptText,
  Settings,
  ShoppingCart,
  Users,
  Vault,
  type LucideIcon,
} from 'lucide-react';
import { useLanguage } from '../i18n/useLanguage';
import { useShopSettings } from '../settings/ShopSettingsProvider';
import BackupReminder from './BackupReminder';
import { BannerStack } from './Banner';
import CopyTime from './CopyTime';
import PendingBanner from './PendingBanner';
import { useBackupStatus } from './useBackupStatus';
import { useBanner } from './useBanner';
import { canOpenPage, NAV_GROUP_ORDER, NAV_GROUPS, PAGE_IDS, type PageId } from '../i18n/types';
import { lastCopy } from '../utils/backupStatus';
import { formatDay } from '../utils/dates';

interface LayoutProps {
  activePage: PageId;
  onNavigate: (page: PageId) => void;
  shopName: string;
  username: string;
  role: PosUser['role'];
  children: ReactNode;
}

const PAGE_ICONS: Record<PageId, LucideIcon> = {
  sales: ShoppingCart,
  products: Package,
  history: ReceiptText,
  register: Vault,
  debts: HandCoins,
  reports: ChartColumn,
  users: Users,
  settings: Settings,
  failureLog: ClipboardList,
};

function PageIcon({ page }: { page: PageId }) {
  const Icon = PAGE_ICONS[page];
  return <Icon aria-hidden="true" className="size-5 shrink-0" />;
}

export default function Layout({ activePage, onNavigate, shopName, username, role, children }: LayoutProps) {
  const { t } = useLanguage();
  const { settings } = useShopSettings();
  const { lock, logout } = useAuth();
  const { clear: clearBanners } = useBanner();
  const { status: backupStatus } = useBackupStatus();
  const copy = lastCopy(backupStatus);
  const [menuOpen, setMenuOpen] = useState(false);
  const menuButton = useRef<HTMLButtonElement>(null);
  const activeMenuItem = useRef<HTMLButtonElement>(null);
  const isSalesPage = activePage === 'sales';
  const today = formatDay(new Date().toISOString(), settings.timeZone);
  const brandInitial = shopName.trim().charAt(0) || t.appName.charAt(0);
  const pages = PAGE_IDS.filter((page) => canOpenPage(page, role));

  useEffect(() => {
    if (menuOpen) activeMenuItem.current?.focus();
  }, [menuOpen]);

  const closeMenu = () => {
    setMenuOpen(false);
    menuButton.current?.focus();
  };

  // A message belongs to the page it was shown on.
  const handleNavigate = (page: PageId) => {
    clearBanners();
    onNavigate(page);
    if (menuOpen) closeMenu();
  };

  const handleLogout = () => {
    clearBanners();
    void logout();
  };

  const handleMenuKeyDown = (event: KeyboardEvent<HTMLElement>) => {
    if (menuOpen && event.key === 'Escape') closeMenu();
  };

  return (
    <div className="drawer min-[1100px]:drawer-open">
      <input
        id="safqa-drawer"
        type="checkbox"
        className="drawer-toggle"
        tabIndex={-1}
        aria-hidden="true"
        checked={menuOpen}
        onChange={(event) => setMenuOpen(event.target.checked)}
      />
      <div className={`drawer-content flex flex-col ${isSalesPage ? 'h-dvh' : 'min-h-screen'}`}>
        <div className="navbar shrink-0 gap-3 bg-base-200 px-4">
          {/* This side keeps its full width, so the other one shrinks its name instead of being drawn over. */}
          <div className="navbar-start w-auto flex-1 gap-3">
            <button
              ref={menuButton}
              type="button"
              aria-expanded={menuOpen}
              aria-controls="safqa-menu"
              className="btn btn-ghost drawer-button min-[1100px]:hidden"
              onClick={() => setMenuOpen(true)}
            >
              <Menu aria-hidden="true" className="size-5" />
              <span className="max-sm:sr-only">{t.shell.menuTitle}</span>
            </button>
            <span className="whitespace-nowrap text-lg font-bold">{t.nav[activePage]}</span>
          </div>
          <div className="navbar-end w-auto min-w-0 gap-3">
            <bdi dir="ltr" className="hidden shrink-0 text-sm opacity-70 md:inline">{today}</bdi>
            <span className="flex min-w-0 items-baseline gap-1 text-sm max-sm:hidden">
              <span className="tooltip tooltip-bottom min-w-0" data-tip={username}>
                <bdi className="block max-w-40 truncate opacity-70">{username}</bdi>
              </span>
              <span className="shrink-0 opacity-70">({t.status[role]})</span>
            </span>
            {/* The till stays as it is behind the lock screen, a sale in progress included. */}
            <button type="button" className="btn btn-sm btn-ghost shrink-0" title={t.shell.lockNow} onClick={lock}>
              <Lock aria-hidden="true" className="size-4" />
              <span className="max-sm:sr-only">{t.shell.lockNow}</span>
            </button>
            <button type="button" className="btn btn-sm btn-ghost" onClick={handleLogout}>
              {t.auth.logout}
            </button>
          </div>
        </div>
        <main className={`flex-1 p-4 lg:p-6 ${isSalesPage ? 'flex min-h-0 w-full max-w-none flex-col overflow-hidden' : 'mx-auto w-full max-w-7xl pb-8 lg:pb-10'}`}>
          {/* The banners sit above the page. On the selling page they shrink the workspace, so the total and Pay stay in view. */}
          {isSalesPage ? (
            <div className="max-h-[30%] shrink-0 overflow-y-auto">
              <BannerStack />
              <PendingBanner />
              <BackupReminder />
            </div>
          ) : (
            <>
              <BannerStack />
              <PendingBanner />
              <BackupReminder />
            </>
          )}
          {children}
        </main>
      </div>
      <div className="drawer-side transition-[opacity]">
        <label
          htmlFor="safqa-drawer"
          aria-label={t.shell.closeSidebar}
          className="drawer-overlay"
        ></label>
        <nav
          id="safqa-menu"
          aria-label={t.shell.menuTitle}
          onKeyDown={handleMenuKeyDown}
          className="flex min-h-full w-56 flex-col bg-base-200"
        >
          <div className="flex items-center gap-3 p-4">
            <div className="avatar avatar-placeholder">
              <div className="bg-primary text-primary-content w-12 rounded-box">
                <span className="text-xl font-bold">{brandInitial}</span>
              </div>
            </div>
            <div className="min-w-0 break-words text-lg font-bold leading-tight">{shopName}</div>
          </div>
          <ul className="menu w-full grow gap-2 p-3">
            {NAV_GROUP_ORDER.map((group) => (
              <Fragment key={group}>
                <li>
                  <h2 className="menu-title">{t.navGroups[group]}</h2>
                </li>
                {pages.filter((page) => NAV_GROUPS[page] === group).map((page) => (
                  <li key={page}>
                    <button
                      ref={page === activePage ? activeMenuItem : undefined}
                      type="button"
                      aria-current={page === activePage ? 'page' : undefined}
                      className={page === activePage ? 'menu-active' : undefined}
                      onClick={() => handleNavigate(page)}
                    >
                      <PageIcon page={page} />
                      <span>{t.nav[page]}</span>
                    </button>
                  </li>
                ))}
              </Fragment>
            ))}
          </ul>
          {copy !== null && (
            <div className="px-4 pb-4 text-xs opacity-70">
              <p>{copy.place === 'pc' ? t.backup.lastCopy : t.backup.lastSecondCopy}</p>
              <p><CopyTime at={copy.at} /></p>
            </div>
          )}
        </nav>
      </div>
    </div>
  );
}
