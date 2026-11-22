import { z } from 'zod';

const API_BASE = '/api';

/** localStorage key for the auth token (DRF token auth, `Token` scheme). No `safqa.*`
 * token hint exists in the codebase (`safqa.ui`/`safqa.lang` are UI prefs),
 * so `safqa_token` is used. */
export const AUTH_TOKEN_KEY = 'safqa_token';
/** Window event dispatched on 401 after the stored token is cleared. Pages can
 * listen; the transport never hard-redirects (router owner decides later). */
export const UNAUTHORIZED_EVENT = 'safqa:unauthorized';

export function getAuthToken(): string | null {
  try {
    const raw = localStorage.getItem(AUTH_TOKEN_KEY);
    return raw && raw.trim() ? raw : null;
  } catch {
    return null;
  }
}

export function setAuthToken(token: string): void {
  try {
    localStorage.setItem(AUTH_TOKEN_KEY, token);
  } catch {
    /* storage unavailable — requests simply go unauthenticated */
  }
}

export function clearAuthToken(): void {
  try {
    localStorage.removeItem(AUTH_TOKEN_KEY);
  } catch {
    /* storage unavailable — nothing to clear */
  }
}

function mergeHeaders(init?: RequestInit): Record<string, string> {
  const base: Record<string, string> = { 'Content-Type': 'application/json' };
  const token = getAuthToken();
  if (token) base.Authorization = `Token ${token}`;
  const extra = init?.headers;
  if (!extra) return base;
  const normalized: Record<string, string> =
    extra instanceof Headers
      ? Object.fromEntries(extra.entries())
      : Array.isArray(extra)
        ? Object.fromEntries(extra)
        : (extra as Record<string, string>);
  return { ...base, ...normalized };
}

export class ApiError extends Error {
  status: number;
  payload: unknown;

  constructor(status: number, message: string, payload?: unknown) {
    super(message);
    this.status = status;
    this.payload = payload;
  }
}

async function request<T>(path: string, schema?: z.ZodType<T>, init?: RequestInit): Promise<T> {
  const target = path.startsWith('http') ? path : `${API_BASE}${path}`;
  const response = await fetch(target, {
    ...init,
    headers: mergeHeaders(init),
  });
  if (response.status === 401) {
    clearAuthToken();
    try {
      if (typeof window !== 'undefined') window.dispatchEvent(new CustomEvent(UNAUTHORIZED_EVENT));
    } catch {
      /* event dispatch is best-effort */
    }
  }
  if (!response.ok) {
    let payload: unknown;
    try {
      payload = await response.json();
    } catch {
      payload = undefined;
    }
    throw new ApiError(response.status, `Request failed: ${response.status}`, payload);
  }
  if (response.status === 204) return undefined as T;
  const json: unknown = await response.json();
  return schema ? schema.parse(json) : (json as T);
}

/** Flatten a DRF error payload (or any error) into a readable message. */
export function apiErrorMessage(err: unknown, fallback: string): string {
  if (err instanceof ApiError && err.payload !== undefined) {
    const payload = err.payload;
    if (typeof payload === 'string' && payload) return payload;
    if (Array.isArray(payload) && payload.length) return payload.map(String).join(' ');
    if (typeof payload === 'object' && payload !== null) {
      const messages = Object.values(payload as Record<string, unknown>)
        .flat()
        .filter((part) => typeof part === 'string' || typeof part === 'number')
        .map((part) => String(part));
      if (messages.length) return messages.join(' ');
    }
  }
  // Network failures ("Failed to fetch") and zod dumps are not readable: use the fallback.
  if (err instanceof ApiError && err.message) return err.message;
  return fallback;
}

export const ProductVariantSchema = z.object({
  id: z.number(),
  product: z.number(),
  name: z.string(),
  price: z.string(),
  is_active: z.boolean(),
  sort_order: z.number(),
});
export type ProductVariant = z.infer<typeof ProductVariantSchema>;

export const ProductSchema = z.object({
  id: z.number(),
  name: z.string(),
  category: z.string(),
  price: z.string(),
  is_active: z.boolean(),
  created_at: z.string(),
  updated_at: z.string(),
  variants: z.array(ProductVariantSchema).default([]),
});
export type Product = z.infer<typeof ProductSchema>;

export const ProductFormSchema = z.object({
  name: z.string().trim().min(1),
  category: z.string().trim().max(100).default(''),
  price: z
    .string()
    .regex(/^\d+(\.\d{1,2})?$/)
    .refine((v) => Number.parseFloat(v) > 0, { message: 'invalidPrice' }),
  is_active: z.boolean(),
});
export type ProductForm = z.infer<typeof ProductFormSchema>;

export const SaleItemSchema = z.object({
  id: z.number(),
  sale: z.number(),
  product: z.number(),
  product_name: z.string(),
  variant: z.number().nullable(),
  variant_name: z.string(),
  unit_price: z.string(),
  quantity: z.number(),
  line_total: z.string(),
});

export const SalePaymentSchema = z.object({
  id: z.number(),
  sale: z.number(),
  amount: z.string(),
  method: z.string(),
  occurred_at: z.string(),
  recorded_by: z.number().nullable(),
  cash_attached: z.boolean().nullable().optional(),
});

export const SaleSchema = z.object({
  id: z.number(),
  order_number: z.number(),
  occurred_at: z.string(),
  total: z.string(),
  status: z.string(),
  method: z.string(),
  amount_paid: z.string(),
  remaining: z.string(),
  created_by: z.number().nullable(),
  created_by_username: z.string().nullable().optional(),
  is_cancelled: z.boolean(),
  notes: z.string().default(''),
  cash_attached: z.boolean().nullable().optional(),
  items: z.array(SaleItemSchema),
  payments: z.array(SalePaymentSchema),
});
export type Sale = z.infer<typeof SaleSchema>;

export const DebtPaymentSchema = z.object({
  id: z.number(),
  debt: z.number(),
  amount: z.string(),
  method: z.string().default('cash'),
  occurred_at: z.string(),
  recorded_by: z.number().nullable(),
  cash_attached: z.boolean().nullable().optional(),
});

export const DebtSchema = z.object({
  id: z.number(),
  customer_name: z.string(),
  sale: z.number().nullable(),
  original_amount: z.string(),
  remaining_balance: z.string(),
  status: z.string(),
  notes: z.string().default(''),
  created_by: z.number().nullable(),
  created_at: z.string(),
  updated_at: z.string(),
  payments: z.array(DebtPaymentSchema),
});
export type Debt = z.infer<typeof DebtSchema>;

export const OutstandingEntrySchema = z.object({
  customer_name: z.string(),
  total_outstanding: z.string(),
  count: z.number(),
});
export type OutstandingEntry = z.infer<typeof OutstandingEntrySchema>;

export const LedgerDebtEntrySchema = z.object({
  kind: z.literal('debt'),
  id: z.number(),
  amount: z.string(),
  remaining_balance: z.string(),
  status: z.string(),
  occurred_at: z.string(),
  sale_id: z.number().nullable(),
  order_number: z.number().nullable(),
  notes: z.string().default(''),
});
export const LedgerPaymentEntrySchema = z.object({
  kind: z.literal('payment'),
  id: z.number(),
  amount: z.string(),
  method: z.string(),
  occurred_at: z.string(),
  debt_id: z.number(),
  recorded_by: z.number().nullable(),
});
export const LedgerEntrySchema = z.union([LedgerDebtEntrySchema, LedgerPaymentEntrySchema]);

export const CustomerHistorySchema = z.object({
  customer_name: z.string(),
  entries: z.array(LedgerEntrySchema),
  total_remaining: z.string(),
  debt_count: z.number(),
  payment_count: z.number(),
});
export type CustomerHistory = z.infer<typeof CustomerHistorySchema>;

export const UnifiedPaymentSchema = z.object({
  id: z.string(),
  kind: z.string(),
  amount: z.string(),
  method: z.string(),
  occurred_at: z.string(),
  sale_id: z.number().nullable(),
  debt_id: z.number().nullable(),
  customer_name: z.string(),
  order_number: z.number().nullable(),
  recorded_by: z.number().nullable(),
});
export type UnifiedPayment = z.infer<typeof UnifiedPaymentSchema>;

export interface UnifiedPaymentsParams {
  from_date?: string;
  to_date?: string;
  method?: string;
}

export const AuthResponseSchema = z.object({
  token: z.string(),
  username: z.string(),
  role: z.string(),
  must_change_password: z.boolean(),
});
export type AuthResponse = z.infer<typeof AuthResponseSchema>;

export const MeResponseSchema = z.object({
  username: z.string(),
  role: z.string(),
  must_change_password: z.boolean(),
});

export const PosUserSchema = z.object({
  id: z.number(),
  username: z.string(),
  role: z.string(),
  is_active: z.boolean(),
  must_change_password: z.boolean(),
});
export type PosUser = z.infer<typeof PosUserSchema>;

export const AuditEntrySchema = z.object({
  id: z.number(),
  user: z.number().nullable(),
  username: z.string().nullable().default(null),
  action: z.string(),
  entity_type: z.string(),
  entity_id: z.number().nullable(),
  occurred_at: z.string(),
  details: z.record(z.string(), z.unknown()).default({}),
});
export type AuditEntry = z.infer<typeof AuditEntrySchema>;

export const AppSettingSchema = z.object({
  key: z.string(),
  value: z.string(),
  updated_at: z.string(),
});

function pageSchema<T>(item: z.ZodType<T>) {
  return z.object({
    count: z.number(),
    next: z.string().nullable(),
    previous: z.string().nullable(),
    results: z.array(item),
  });
}

/** Fetch every page of a paginated endpoint. */
async function fetchAll<T>(path: string, item: z.ZodType<T>): Promise<T[]> {
  interface Page {
    count: number;
    next: string | null;
    previous: string | null;
    results: T[];
  }
  const out: T[] = [];
  let url: string | null = path;
  while (url) {
    const page: Page = await request(url, pageSchema(item) as unknown as z.ZodType<Page>);
    out.push(...page.results);
    // DRF builds `next` as an absolute backend URL; go back through the proxy with a relative path.
    if (page.next) {
      const u = new URL(page.next, window.location.origin);
      url = u.pathname.replace(/^\/api/, '') + u.search;
    } else {
      url = null;
    }
  }
  return out;
}

export const ReceiptResponseSchema = z.object({
  receipt: z.string(),
  width: z.number().optional(),
  printed: z.boolean().optional(),
  message: z.string().optional(),
});

export const SettingsMapSchema = z.record(z.string(), z.string());
export type SettingsMap = z.infer<typeof SettingsMapSchema>;

// Cash register
export const RegisterSessionSchema = z.object({
  id: z.number(),
  status: z.string(),
  opened_at: z.string(),
  closed_at: z.string().nullable(),
  opening_float: z.string(),
  closing_count: z.string().nullable(),
  expected_total: z.string().nullable(),
  difference: z.string().nullable(),
  opened_by: z.number().nullable(),
  closed_by: z.number().nullable(),
  opening_note: z.string(),
  closing_note: z.string(),
});
export type RegisterSession = z.infer<typeof RegisterSessionSchema>;

export const RegisterSummarySchema = z.object({
  opening: z.string(),
  sales_cash_total: z.string(),
  sales_cash_count: z.number(),
  debt_cash_total: z.string(),
  debt_cash_count: z.number(),
  cash_in_total: z.string(),
  cash_out_total: z.string(),
  expected: z.string(),
  counted: z.string().nullable(),
  difference: z.string().nullable(),
});
export type RegisterSummary = z.infer<typeof RegisterSummarySchema>;

export const CurrentRegisterSchema = z.object({
  session: RegisterSessionSchema.nullable(),
  summary: RegisterSummarySchema.nullable(),
});

export const CloseRegisterResponseSchema = z.object({
  session: RegisterSessionSchema,
  summary: RegisterSummarySchema,
});

export const RegisterMovementSchema = z.object({
  id: z.number(),
  session: z.number(),
  kind: z.string(),
  amount: z.string(),
  reason: z.string(),
  sale: z.number().nullable(),
  sale_payment: z.number().nullable(),
  debt_payment: z.number().nullable(),
  method: z.string(),
  created_by: z.number().nullable(),
  occurred_at: z.string(),
});
export type RegisterMovement = z.infer<typeof RegisterMovementSchema>;

export interface SaleLineInput {
  variant: number;
  quantity: number;
}

export interface ProductListParams {
  search?: string;
  ordering?: string;
  is_active?: boolean;
  category?: string;
}

function productListPath(params?: ProductListParams): string {
  const query = new URLSearchParams();
  if (params?.search) query.set('search', params.search);
  if (params?.ordering) query.set('ordering', params.ordering);
  if (params?.category) query.set('category', params.category);
  if (params?.is_active !== undefined)
    query.set('is_active', params.is_active ? 'true' : 'false');
  const suffix = query.toString();
  return suffix ? `/products/?${suffix}` : '/products/';
}

export interface SaleListParams {
  search?: string;
  ordering?: string;
  status?: string;
  method?: string;
  is_cancelled?: boolean;
  preset?: string;
  from_date?: string;
  to_date?: string;
}

function saleListPath(params?: SaleListParams): string {
  const query = new URLSearchParams();
  if (params?.search) query.set('search', params.search);
  if (params?.ordering) query.set('ordering', params.ordering);
  if (params?.status) query.set('status', params.status);
  if (params?.method) query.set('method', params.method);
  if (params?.is_cancelled !== undefined)
    query.set('is_cancelled', params.is_cancelled ? 'true' : 'false');
  if (params?.preset) query.set('preset', params.preset);
  if (params?.from_date) query.set('from_date', params.from_date);
  if (params?.to_date) query.set('to_date', params.to_date);
  const suffix = query.toString();
  return suffix ? `/sales/?${suffix}` : '/sales/';
}

export const BestSellerItemSchema = z.object({
  product_id: z.number(),
  product_name: z.string(),
  variant_id: z.number().nullable().default(null),
  variant_name: z.string().default(''),
  quantity_sold: z.number(),
  revenue: z.string(),
});

export const SalesReportSummarySchema = z.object({
  total_sales: z.string(),
  order_count: z.number(),
  average_order: z.string(),
  total_items_sold: z.number(),
  total_paid: z.string().optional(),
  total_remaining: z.string().optional(),
});

export const SalesReportSchema = z.object({
  period_label: z.string(),
  from_date: z.string(),
  to_date: z.string(),
  summary: SalesReportSummarySchema,
  cancelled: z.object({
    count: z.number(),
    total: z.string(),
  }),
  best_sellers: z.array(BestSellerItemSchema),
  by_method: z.record(z.string(), z.string()),
  by_status: z.record(z.string(), z.string()),
});
export type SalesReport = z.infer<typeof SalesReportSchema>;



export interface ReportParams {
  preset?: string;
  from_date?: string;
  to_date?: string;
}

function reportParamsQuery(params?: ReportParams): string {
  const query = new URLSearchParams();
  if (params?.preset) query.set('preset', params.preset);
  if (params?.from_date) query.set('from_date', params.from_date);
  if (params?.to_date) query.set('to_date', params.to_date);
  const s = query.toString();
  return s ? `?${s}` : '';
}

export interface AuditListParams {
  action?: string;
  entity_type?: string;
  user?: number;
  search?: string;
}

function auditListPath(params?: AuditListParams): string {
  const query = new URLSearchParams();
  if (params?.action) query.set('action', params.action);
  if (params?.entity_type) query.set('entity_type', params.entity_type);
  if (params?.user !== undefined) query.set('user', `${params.user}`);
  if (params?.search) query.set('search', params.search);
  const suffix = query.toString();
  return suffix ? `/audit-log/?${suffix}` : '/audit-log/';
}

function jsonBody(data: unknown): RequestInit {
  return { body: JSON.stringify(data) };
}

export const api = {
  allProducts: (params?: ProductListParams) =>
    fetchAll(productListPath(params), ProductSchema),
  listSettings: () => request('/settings/', pageSchema(AppSettingSchema)),
  allSales: (params?: SaleListParams) => fetchAll(saleListPath(params), SaleSchema),
  createProduct: (data: ProductForm) =>
    request('/products/', ProductSchema, { method: 'POST', ...jsonBody(data) }),
  updateProduct: (id: number, data: Partial<ProductForm>) =>
    request(`/products/${id}/`, ProductSchema, { method: 'PATCH', ...jsonBody(data) }),
  deleteProduct: (id: number, force = false) =>
    request<void>(`/products/${id}/${force ? '?force=true' : ''}`, undefined, { method: 'DELETE' }),

  allVariants: (params?: { product?: number; is_active?: boolean }) => {
    const query = new URLSearchParams();
    if (params?.product !== undefined) query.set('product', `${params.product}`);
    if (params?.is_active !== undefined)
      query.set('is_active', params.is_active ? 'true' : 'false');
    const suffix = query.toString();
    return fetchAll(suffix ? `/variants/?${suffix}` : '/variants/', ProductVariantSchema);
  },
  createVariant: (data: { product: number; name: string; price: string; is_active?: boolean; sort_order?: number }) =>
    request('/variants/', ProductVariantSchema, { method: 'POST', ...jsonBody(data) }),
  updateVariant: (id: number, data: Partial<{ name: string; price: string; is_active: boolean; sort_order: number }>) =>
    request(`/variants/${id}/`, ProductVariantSchema, { method: 'PATCH', ...jsonBody(data) }),
  deleteVariant: (id: number, force = false) =>
    request<void>(`/variants/${id}/${force ? '?force=true' : ''}`, undefined, { method: 'DELETE' }),

  createSale: (
    lines: SaleLineInput[],
    options?: { status?: string; method?: string; amount_paid?: string; customer_name?: string; notes?: string; client_reference?: string },
  ) =>
    request('/sales/', SaleSchema, {
      method: 'POST',
      ...jsonBody({ lines, status: 'paid', method: 'cash', ...options }),
    }),
  cancelSale: (id: number) =>
    request(`/sales/${id}/cancel/`, SaleSchema, { method: 'POST', ...jsonBody({}) }),

  createDebtPayment: (debt: number, amount: string, method?: string) =>
    request('/debt-payments/', DebtPaymentSchema, {
      method: 'POST',
      ...jsonBody({ debt, amount, ...(method ? { method } : {}) }),
    }),
  listDebts: (params?: { search?: string; status?: string; ordering?: string }) => {
    const query = new URLSearchParams();
    if (params?.search) query.set('search', params.search);
    if (params?.status) query.set('status', params.status);
    if (params?.ordering) query.set('ordering', params.ordering);
    const suffix = query.toString();
    return request(suffix ? `/debts/?${suffix}` : '/debts/', pageSchema(DebtSchema));
  },
  allDebts: (params?: { search?: string; status?: string; ordering?: string }) => {
    const query = new URLSearchParams();
    if (params?.search) query.set('search', params.search);
    if (params?.status) query.set('status', params.status);
    if (params?.ordering) query.set('ordering', params.ordering);
    const suffix = query.toString();
    return fetchAll(suffix ? `/debts/?${suffix}` : '/debts/', DebtSchema);
  },
  createDebt: (data: { customer_name: string; original_amount: string; notes?: string }) =>
    request('/debts/', DebtSchema, { method: 'POST', ...jsonBody(data) }),
  getDebt: (id: number) =>
    request(`/debts/${id}/`, DebtSchema),
  updateDebt: (id: number, data: Partial<{ customer_name: string; original_amount: string; notes: string }>) =>
    request(`/debts/${id}/`, DebtSchema, { method: 'PATCH', ...jsonBody(data) }),
  deleteDebt: (id: number) =>
    request<void>(`/debts/${id}/`, undefined, { method: 'DELETE' }),
  getOutstanding: () =>
    request('/debts/outstanding/', z.array(OutstandingEntrySchema)),
  getCustomerHistory: (customer: string) =>
    request(`/debts/customer_history/?customer=${encodeURIComponent(customer.trim())}`, CustomerHistorySchema),
  getUnifiedPayments: (params?: UnifiedPaymentsParams) => {
    const query = new URLSearchParams();
    if (params?.from_date) query.set('from_date', params.from_date);
    if (params?.to_date) query.set('to_date', params.to_date);
    if (params?.method) query.set('method', params.method);
    const suffix = query.toString();
    return request(suffix ? `/payments/history/?${suffix}` : '/payments/history/', z.array(UnifiedPaymentSchema));
  },
  getDebtStatement: (customer: string) =>
    request(`/debts/statement/?customer=${encodeURIComponent(customer.trim())}`, ReceiptResponseSchema),
  updateSetting: (key: string, value: string) =>
    request(`/settings/${encodeURIComponent(key)}/`, AppSettingSchema, {
      method: 'PUT',
      ...jsonBody({ key, value }),
    }),
  // Cash register
  getCurrentRegister: () =>
    request('/register/sessions/current/', CurrentRegisterSchema),
  openRegister: (opening_float: string, note?: string) =>
    request('/register/sessions/open/', RegisterSessionSchema, {
      method: 'POST',
      ...jsonBody(note ? { opening_float, note } : { opening_float }),
    }),
  closeRegister: (id: number, counted_total: string, note?: string) =>
    request(`/register/sessions/${id}/close/`, CloseRegisterResponseSchema, {
      method: 'POST',
      ...jsonBody(note ? { counted_total, note } : { counted_total }),
    }),
  getRegisterSummary: (id: number) =>
    request(`/register/sessions/${id}/summary/`, RegisterSummarySchema),
  allRegisterSessions: () =>
    fetchAll('/register/sessions/?ordering=-opened_at', RegisterSessionSchema),
  allRegisterMovements: (sessionId?: number) =>
    fetchAll(
      sessionId !== undefined
        ? `/register/movements/?session=${sessionId}`
        : '/register/movements/',
      RegisterMovementSchema,
    ),
  createCashMovement: (kind: 'cash_in' | 'cash_out', amount: string, reason: string, session?: number) =>
    request('/register/movements/', RegisterMovementSchema, {
      method: 'POST',
      ...jsonBody(session !== undefined ? { kind, amount, reason, session } : { kind, amount, reason }),
    }),
  getRegisterReceipt: (id: number) =>
    request(`/register/sessions/${id}/receipt/`, ReceiptResponseSchema),

  // Reports
  getSalesReport: (params?: ReportParams) =>
    request(`/reports/sales/${reportParamsQuery(params)}`, SalesReportSchema),
  // Phase 5 auth + users + audit
  login: (username: string, password: string) =>
    request('/auth/login/', AuthResponseSchema, {
      method: 'POST',
      ...jsonBody({ username, password }),
    }),
  me: () => request('/auth/me/', MeResponseSchema),
  logout: () =>
    request<void>('/auth/logout/', undefined, { method: 'POST', ...jsonBody({}) }),
  changePassword: (current: string, next: string) =>
    request('/auth/change-password/', z.object({ token: z.string() }), {
      method: 'POST',
      ...jsonBody({ current, new: next }),
    }),
  listPosUsers: () =>
    request('/users/', z.array(PosUserSchema)),
  createPosUser: (data: { username: string; password: string; role: string }) =>
    request('/users/', PosUserSchema, { method: 'POST', ...jsonBody(data) }),
  updatePosUser: (id: number, data: Partial<{ role: string; is_active: boolean; password: string }>) =>
    request(`/users/${id}/`, PosUserSchema, { method: 'PATCH', ...jsonBody(data) }),
  resetPassword: (user_id: number, next: string) =>
    request('/auth/reset-password/', z.object({ ok: z.boolean() }), {
      method: 'POST',
      ...jsonBody({ user_id, new: next }),
    }),
  allAudit: (params?: AuditListParams) =>
    fetchAll(auditListPath(params), AuditEntrySchema),

  /** All settings as a key→value map. */
  async settingsMap(): Promise<SettingsMap> {
    try {
      const page = await api.listSettings();
      return Object.fromEntries(page.results.map((s) => [s.key, s.value]));
    } catch {
      return {};
    }
  },

  /** Shop display name from backend settings, with fallback. */
  async shopName(fallback: string): Promise<string> {
    try {
      const page = await api.listSettings();
      const entry = page.results.find((s) => s.key === 'shop_name');
      return entry && entry.value ? entry.value : fallback;
    } catch {
      return fallback;
    }
  },
};

/** Display label for a sellable line: "Tea (Large)" or plain "Tea". */
export function variantLabel(productName: string, variantName?: string | null): string {
  const v = (variantName ?? '').trim();
  return v ? `${productName} (${v})` : productName;
}

/** Active, sale-ready variants of a product, in backend order. */
export function activeVariants(product: Product): ProductVariant[] {
  return (product.variants ?? []).filter((v) => v.is_active);
}
