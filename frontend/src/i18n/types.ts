export type Language = 'ar' | 'en';

export interface Strings {
  appName: string;
  nav: {
    sales: string;
    products: string;
    history: string;
    register: string;
    debts: string;
    payments: string;
    reports: string;
    users: string;
    settings: string;
  };
  common: {
    save: string;
    cancel: string;
    add: string;
    edit: string;
    delete: string;
    search: string;
    print: string;
    close: string;
    confirm: string;
    open: string;
    retry: string;
    loading: string;
    noResults: string;
    view: string;
  };
  shell: {
    menuTitle: string;
    openMenu: string;
    closeSidebar: string;
    switchToEnglish: string;
    switchToArabic: string;
    loggedInAsAdmin: string;
  };
  navGroups: Record<NavGroup, string>;
  dashboard: {
    totalRevenue: string;
    totalOrders: string;
  };
  tables: {
    order: string;
    date: string;
    total: string;
    status: string;
    method: string;
    paid: string;
    remaining: string;
    customer: string;
    original: string;
    balance: string;
    product: string;
    price: string;
    amount: string;
    user: string;
    quantity: string;
    actions: string;
  };
  status: {
    paid: string;
    partial: string;
    debt: string;
    cash: string;
    card: string;
    other: string;
    open: string;
    settled: string;
    active: string;
    inactive: string;
    admin: string;
    user: string;
    cancelled: string;
  };
  presets: {
    today: string;
    thisWeek: string;
    thisMonth: string;
    allTime: string;
    custom: string;
  };
  historyPage: {
    title: string;
    searchPlaceholder: string;
    itemsCount: string;
    detailsTitle: string;
    itemsInSale: string;
    reprintReceipt: string;
    noSales: string;
    allStatuses: string;
    cancelledBanner: string;
    cashier: string;
  };
  reports: {
    averageOrder: string;
    bestSellers: string;
    quantity: string;
    revenue: string;
    totalRevenue: string;
    totalOrders: string;
    itemsSold: string;
    paymentBreakdown: string;
    cancelledOrders: string;
    printReport: string;
    period: string;
    noData: string;
    rank: string;
    reportTitle: string;
    customEmptyNotice: string;
    cancelledNotice: string;
  };
  forms: {
    name: string;
    category: string;
    price: string;
    variant: string;
    quantity: string;
    amount: string;
    method: string;
    customer: string;
    active: string;
    shopName: string;
    receiptHeader: string;
    receiptFooter: string;
    autoPrint: string;
    fromDate: string;
    toDate: string;
    currency: string;
  };
  actions: {
    addProduct: string;
    editProduct: string;
    deleteProduct: string;
    forceDelete: string;
    deactivateProduct: string;
    activateProduct: string;
    clearCart: string;
    saveSale: string;
    newSale: string;
    recordPayment: string;
    payInFull: string;
    cancelSale: string;
    applyFilters: string;
    clearFilters: string;
  };
  messages: {
    saleSaved: string;
    productSaved: string;
    productDeactivated: string;
    productActivated: string;
    forceDeleted: string;
    cartEmpty: string;
    deleteProductConfirm: string;
    deleteBlocked: string;
    paymentRecorded: string;
    cancelSaleConfirm: string;
    changesSaved: string;
    invalidPrice: string;
    amountExceeds: string;
    fieldRequired: string;
    cashMissed: string;
    saveFailed: string;
    forbidden: string;
  };
  usersPage: {
    title: string;
    addUser: string;
    username: string;
    password: string;
    role: string;
    active: string;
    deactivate: string;
    resetPassword: string;
    newPassword: string;
  };
  auth: {
    login: string;
    logout: string;
    username: string;
    password: string;
    currentPassword: string;
    newPassword: string;
    confirmPassword: string;
    changePassword: string;
    forceChangeNotice: string;
    loginFailed: string;
    passwordChanged: string;
    passwordTooShort: string;
    passwordsMismatch: string;
  };
  audit: {
    title: string;
    filterAction: string;
    filterEntity: string;
    all: string;
  };
  settingsPage: {
    languageLabel: string;
  };
  products: {
    showInactive: string;
    showActiveOnly: string;
    inactiveOnly: string;
    allCategories: string;
    forceDeleteConfirm: string;
    empty: string;
    variants: string;
    addVariant: string;
  };
  sales: {
    pickerTitle: string;
    pickerSearch: string;
    cartTitle: string;
    emptyCart: string;
    subtotal: string;
    total: string;
    lastSale: string;
    chooseVariant: string;
    showAll: string;
    showLess: string;
    newItems: string;
    noCategory: string;
    previous: string;
    next: string;
    cardHint: string;
  };
  checkout: {
    title: string;
    status: string;
    paid: string;
    partial: string;
    debt: string;
    amountPaid: string;
    remaining: string;
    customerName: string;
    customerPlaceholder: string;
    customerRequired: string;
    confirmSale: string;
    note: string;
    notePlaceholder: string;
  };
  debts: {
    title: string;
    outstanding: string;
    totalOwed: string;
    openCount: string;
    searchPlaceholder: string;
    addDebt: string;
    editDebt: string;
    deleteDebt: string;
    deleteConfirm: string;
    deleteBlocked: string;
    recordPayment: string;
    paymentAmount: string;
    statement: string;
    ledger: string;
    notes: string;
    noDebts: string;
    saleLink: string;
    saleLinkedAmount: string;
  };
  payments: {
    title: string;
    noPayments: string;
    allMethods: string;
    kindSale: string;
    kindDebt: string;
    related: string;
  };
  register: {
    title: string;
    openRegister: string;
    closeRegister: string;
    openingFloat: string;
    countedTotal: string;
    expectedTotal: string;
    difference: string;
    cashIn: string;
    cashOut: string;
    reason: string;
    salesCash: string;
    debtCash: string;
    currentSession: string;
    noOpenSession: string;
    openSuccess: string;
    closeSuccess: string;
    alreadyOpen: string;
    receiptTitle: string;
    printClose: string;
    history: string;
    movements: string;
    emptyHistory: string;
    emptyMovements: string;
    openNote: string;
    closeNote: string;
    confirmClose: string;
    countedHint: string;
    surplus: string;
    shortage: string;
    balanced: string;
    movementRecorded: string;
    invalidAmount: string;
    reasonRequired: string;
    session: string;
    openedAt: string;
    closedAt: string;
    opening: string;
    counted: string;
    expected: string;
    kind: string;
    lastSession: string;
  };
  receipt: {
    title: string;
  };
  pageDescription: {
    history: string;
    register: string;
    debts: string;
    payments: string;
    reports: string;
  };
}

export type PageId =
  | 'sales'
  | 'products'
  | 'history'
  | 'register'
  | 'debts'
  | 'payments'
  | 'reports'
  | 'users'
  | 'settings';

export type NavGroup = 'daily' | 'credit' | 'manage';

export const NAV_GROUPS: Record<PageId, NavGroup> = {
  sales: 'daily',
  products: 'daily',
  history: 'daily',
  register: 'daily',
  debts: 'credit',
  payments: 'credit',
  reports: 'manage',
  users: 'manage',
  settings: 'manage',
};

export const NAV_GROUP_ORDER: NavGroup[] = ['daily', 'credit', 'manage'];

export const PAGE_IDS: PageId[] = [
  'sales',
  'products',
  'history',
  'register',
  'debts',
  'payments',
  'reports',
  'users',
  'settings',
];
