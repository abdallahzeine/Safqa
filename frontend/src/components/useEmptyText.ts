import { useAuth } from '../auth/AuthContext';
import { useLanguage } from '../i18n/useLanguage';
import { emptyText, type EmptyName, type EmptyPage } from '../utils/emptyText';

/**
 * The text for an empty list, in the shop's language. `filterOn` is true only when a search or filter
 * the person turned on is narrowing the list. The role is the signed-in person's (null on Recovery).
 */
export function useEmptyText(): (page: EmptyPage, filterOn: boolean) => string {
  const { t } = useLanguage();
  const { user } = useAuth();
  const role = user?.is_admin ? 'admin' : (user?.role ?? null);
  return (page, filterOn) => t.empty[emptyText(page, filterOn, role).slice('empty.'.length) as EmptyName];
}
