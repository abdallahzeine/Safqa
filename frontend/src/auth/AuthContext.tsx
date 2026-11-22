import { createContext, useCallback, useContext, useEffect, useMemo, useState } from 'react';
import type { ReactNode } from 'react';
import {
  UNAUTHORIZED_EVENT,
  api,
  clearAuthToken,
  getAuthToken,
  setAuthToken,
  type AuthResponse,
} from '../api/client';

export interface AuthUser {
  username: string;
  role: string;
  mustChangePassword: boolean;
}

interface AuthContextValue {
  user: AuthUser | null;
  loading: boolean;
  isAdmin: boolean;
  login: (username: string, password: string) => Promise<AuthResponse>;
  logout: () => Promise<void>;
  refreshMustChange: (value: boolean) => void;
}

const AuthContext = createContext<AuthContextValue | null>(null);

const USER_KEY = 'safqa_user';

function loadCachedUser(): AuthUser | null {
  try {
    const raw = localStorage.getItem(USER_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as AuthUser;
    if (typeof parsed.username !== 'string') return null;
    return parsed;
  } catch {
    return null;
  }
}

export function AuthProvider({ children }: { children: ReactNode }) {
  const [user, setUser] = useState<AuthUser | null>(() =>
    getAuthToken() ? loadCachedUser() : null,
  );
  const [loading, setLoading] = useState(() => !!getAuthToken());

  // Re-validate must-change flag from backend on refresh (source of truth).
  // Fail-closed: keep cached flag if backend unreachable.
  useEffect(() => {
    // `loading` already starts false when there is no token.
    if (!getAuthToken()) return;
    let live = true;
    api
      .me()
      .then((me) => {
        if (!live) return;
        const next: AuthUser = {
          username: me.username,
          role: me.role,
          mustChangePassword: me.must_change_password,
        };
        setUser(next);
        try {
          localStorage.setItem(USER_KEY, JSON.stringify(next));
        } catch {
          /* ignore */
        }
      })
      .catch(() => {
        if (!live) return;
        if (!getAuthToken()) {
          setUser(null);
          try {
            localStorage.removeItem(USER_KEY);
          } catch {
            /* ignore */
          }
        }
      })
      .finally(() => {
        if (live) setLoading(false);
      });
    return () => {
      live = false;
    };
  }, []);

  const logout = useCallback(async () => {
    try {
      if (getAuthToken()) await api.logout();
    } catch {
      /* token may already be invalid — still clear locally */
    }
    clearAuthToken();
    try {
      localStorage.removeItem(USER_KEY);
    } catch {
      /* ignore */
    }
    setUser(null);
  }, []);

  useEffect(() => {
    const onUnauthorized = () => {
      clearAuthToken();
      try {
        localStorage.removeItem(USER_KEY);
      } catch {
        /* ignore */
      }
      setUser(null);
    };
    window.addEventListener(UNAUTHORIZED_EVENT, onUnauthorized);
    return () => window.removeEventListener(UNAUTHORIZED_EVENT, onUnauthorized);
  }, []);

  const login = useCallback(async (username: string, password: string) => {
    const res = await api.login(username.trim(), password);
    setAuthToken(res.token);
    const next: AuthUser = {
      username: res.username,
      role: res.role,
      mustChangePassword: res.must_change_password,
    };
    setUser(next);
    try {
      localStorage.setItem(USER_KEY, JSON.stringify(next));
    } catch {
      /* session-only */
    }
    return res;
  }, []);

  const refreshMustChange = useCallback((value: boolean) => {
    setUser((prev) => {
      if (!prev) return prev;
      const next = { ...prev, mustChangePassword: value };
      try {
        localStorage.setItem(USER_KEY, JSON.stringify(next));
      } catch {
        /* ignore */
      }
      return next;
    });
  }, []);

  const value = useMemo<AuthContextValue>(
    () => ({
      user,
      loading,
      isAdmin: user?.role === 'admin',
      login,
      logout,
      refreshMustChange,
    }),
    [user, loading, login, logout, refreshMustChange],
  );

  return <AuthContext.Provider value={value}>{children}</AuthContext.Provider>;
}

export function useAuth(): AuthContextValue {
  const ctx = useContext(AuthContext);
  if (!ctx) throw new Error('useAuth must be used within AuthProvider');
  return ctx;
}
