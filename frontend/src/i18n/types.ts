import type { staffAccessChange } from '../api/contracts';
import type { ErrorMessages, PosUser } from '../api/client';
import type { RecordedCommand } from '../api/recorded';
import type { RecoveryReason } from '../auth/bootScreen';
import type { CandidateCountKey, CandidateWarningCode } from '../utils/candidate';
import type { Preset } from '../utils/period';

export type Language = 'ar' | 'en';

export interface Strings {
  appName: string;
  nav: {
    sales: string;
    products: string;
    history: string;
    register: string;
    debts: string;
    reports: string;
    users: string;
    settings: string;
    failureLog: string;
  };
  failureLog: {
    show: string;
    hide: string;
    open: string;
    refresh: string;
    empty: string;
    time: string;
    problem: string;
    backupFailed: string;
    secondaryFailed: string;
    backupPruning: string;
    messages: {
      daily_backup_failed: Record<'invalid_backup' | 'database_busy' | 'storage_error' | 'storage_full' | 'internal' | 'validation', string>;
      secondary_backup_failed: Record<'invalid_backup' | 'database_busy' | 'storage_error' | 'storage_full' | 'internal' | 'pruning_warnings', string>;
      daily_backup_pruning: Record<'pruning_warnings', string>;
      startup_recovery: Record<RecoveryReason, string>;
      print_failed: Record<
        'printer_missing' | 'print_failed' | 'printer_offline' | 'printer_paper_out' | 'printer_timeout',
        string
      >;
      register_receipt: Record<'closed_expected_mismatch', string>;
      receipt_settings: Record<'default_used', string>;
    };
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
    loadMore: string;
  };
  /**
   * What an empty list says. `emptyText` (utils/emptyText.ts) picks the key: `noMatch` only when a search or
   * filter is on, otherwise the list's own "none yet" line.
   */
  empty: {
    noMatch: string;
    salesNone: string;
    salesAskOwner: string;
    productsAskOwner: string;
    productsAddFirst: string;
    historyNone: string;
    debtsNone: string;
    customerDebtsNone: string;
    customerPaymentsNone: string;
    usersNone: string;
    auditNone: string;
    registerSessionsNone: string;
    registerMovementsNone: string;
    topItemsNone: string;
    dailyCopiesNone: string;
  };
  shell: {
    menuTitle: string;
    closeSidebar: string;
    switchToEnglish: string;
    switchToArabic: string;
    lockNow: string;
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
  presets: Record<Preset, string>;
  dateRange: {
    day: string;
    month: string;
    year: string;
    months: readonly string[];
    pickBoth: string;
    incomplete: string;
    from_after_to: string;
  };
  /** A length of time in the word form its number takes, such as "1 second" or "3 minutes". */
  durations: {
    seconds: (n: number) => string;
    minutes: (n: number) => string;
  };
  historyPage: {
    title: string;
    searchPlaceholder: string;
    /** Table header. */
    items: string;
    /** One text per plural form. Placeholder: {count}. */
    itemsCount: Record<Intl.LDMLPluralRule, string>;
    detailsTitle: string;
    itemsInSale: string;
    reprintReceipt: string;
    cancelledBanner: string;
    cashier: string;
    alreadyCancelled: string;
    cancelNeedsDrawer: string;
    allKinds: string;
    salesTotal: string;
    /** Placeholder: {amount}. */
    returnedAmount: string;
    kind: {
      cash: string;
      card: string;
      later: string;
      part: string;
      paid_off: string;
      returned: string;
      other: string;
    };
    cancelAsk: string;
    cancelGiveBackCash: string;
    cancelGiveBackCashOutside: string;
    cancelGiveBackCard: string;
    cancelGiveBack: string;
    cancelClearsDebt: string;
    cancelStays: string;
  };
  returns: {
    action: string;
    title: string;
    quantity: string;
    remaining: string;
    reason: string;
    receipt: string;
    fullyReturned: string;
    /** A whole-sale cancellation, as a line of a customer's account. */
    cancelledSale: string;
    count: string;
    value: string;
    debtReduced: string;
    cash: string;
    card: string;
    other: string;
    cardTerminal: string;
    netSales: string;
    missingItems: string;
    missingCash: string;
    missingReason: string;
    missingCancelReason: string;
  };
  reports: {
    averageOrder: string;
    bestSellers: string;
    quantity: string;
    revenue: string;
    totalRevenue: string;
    /** After total sales, in the line that shows how net sales is reached. */
    lessReturns: string;
    totalOrders: string;
    itemsSold: string;
    paymentBreakdown: string;
    cancelledOrders: string;
    cancelledInPeriod: string;
    printReport: string;
    period: string;
    noData: string;
    rank: string;
    reportTitle: string;
    cancelledNotice: string;
    payLater: string;
    collectedFromDebts: string;
    manualDebts: string;
    cashier: string;
    allCashiers: string;
    shift: string;
    noShift: string;
    shiftOpen: string;
    forCashier: string;
    forShift: string;
    forShiftNoUser: string;
    byCashier: string;
    orders: string;
    sales: string;
    returnCount: string;
    returnsValue: string;
    cashTaken: string;
    cardTaken: string;
    cashRefunded: string;
    cardRefunded: string;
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
    newSale: string;
    payInFull: string;
    cancelSale: string;
    applyFilters: string;
    clearFilters: string;
  };
  messages: {
    forceDeleted: string;
    deleteProductConfirm: string;
    deleteBlocked: string;
    invalidPrice: string;
    amountExceeds: string;
    /** A typed payment above the most one payment can be. `{amount}` is that largest amount. */
    paymentTooLarge: string;
    fieldRequired: string;
    debtCashMissed: string;
    forbidden: string;
  };
  usersPage: {
    title: string;
    addUser: string;
    username: string;
    password: string;
    role: string;
    active: string;
    turnOff: string;
    turnOn: string;
    turnOffConfirm: string;
    resetPassword: string;
    newPassword: string;
    resetSignedOut: string;
    makeOwner: string;
    makeCashier: string;
    /** Placeholder: {name} (the user whose role changes). */
    makeOwnerConfirm: string;
    /** Placeholder: {name} (the user whose role changes). */
    makeCashierConfirm: string;
    /** The shop's main owner cannot be made a cashier: Rust refuses with a validation error on the role. */
    superuserKeepsOwner: string;
  };
  auth: {
    login: string;
    logout: string;
    username: string;
    password: string;
    needUsername: string;
    needPassword: string;
    currentPassword: string;
    newPassword: string;
    confirmPassword: string;
    changePassword: string;
    forceChangeNotice: string;
    loginFailed: string;
    passwordTooShort: string;
    /** The quiet line under every box where a new password is typed. */
    passwordRule: string;
    passwordsMismatch: string;
    /** Shown once on the login screen after a restore. Placeholder: {date} (the backup's date). */
    restoredTo: string;
    /** The new password is the same as the current one. */
    passwordSame: string;
    forgotPassword: string;
    recoverTitle: string;
    recoverHint: string;
    recoverSubmit: string;
    backToLogin: string;
    needCode: string;
    /** Placeholder: {username}. */
    recoverDone: string;
    /** `{seconds}` is the whole phrase from `durations.seconds`, such as "30 seconds". */
    waitSeconds: string;
    lockedTitle: string;
    /** Placeholder: {username}. */
    lockedHint: string;
    wrongPassword: string;
    unlock: string;
    switchUser: string;
  };
  /** The owner recovery code: shown once at setup, after a reset and when a new one is made. */
  recoveryCode: {
    label: string;
    title: string;
    notice: string;
    confirm: string;
    continue: string;
    settingsTitle: string;
    /** Placeholders: {username}, {date}. */
    madeOn: string;
    /** The code on file will be refused: its maker is no longer an active owner. Placeholder: {username}. */
    notWorking: string;
    none: string;
    make: string;
    makeHint: string;
  };
  audit: {
    customerEdited: string;
    customerMerged: string;
    paymentMoved: string;
    paymentReversed: string;
    title: string;
    time: string;
    who: string;
    what: string;
    entity: {
      user: string;
      sale: string;
      debt: string;
      product: string;
      variant: string;
      register_session: string;
      register_movement: string;
      setting: string;
      record: string;
    };
    changed: string;
    userAdded: string;
    userTurnedOn: string;
    userTurnedOff: string;
    userRoleChanged: string;
    passwordReset: string;
    passwordChanged: string;
    saleSaved: string;
    saleReturned: string;
    saleCancelled: string;
    salePayment: string;
    saleCashMissed: string;
    forCustomer: string;
    debtAdded: string;
    debtUpdated: string;
    debtDeleted: string;
    debtCancelled: string;
    debtPayment: string;
    debtPaymentFrom: string;
    debtCashMissed: string;
    productUpdated: string;
    productAdded: string;
    /** Placeholders: {from}, {to}. */
    productRenamed: string;
    /** Placeholders: {label}, {from}, {to}. */
    productCategoryChanged: string;
    productTurnedOn: string;
    noCategory: string;
    /** Between two changes of one save. */
    separator: string;
    /** Placeholders: {name}, {product}, {price}. */
    variantAdded: string;
    /** Placeholders: {product}, {name}, {from}, {to}. */
    variantPriceChanged: string;
    /** Placeholders: {from}, {product}, {name}. */
    variantRenamed: string;
    /** Placeholders: {name}, {product}. */
    variantTurnedOnOf: string;
    variantTurnedOffOf: string;
    variantRemovedOf: string;
    /** Placeholders: {setting}, {from}, {to}. */
    settingChanged: string;
    /** Placeholders: {setting}, {to}. */
    settingSet: string;
    settingChangedUnknown: string;
    settingNames: {
      shop_name: string;
      language: string;
      currency: string;
      receipt_header: string;
      receipt_footer: string;
      auto_print: string;
      printer_name: string;
      paper_width: string;
      idle_lock_minutes: string;
      time_zone: string;
      day_ends_at: string;
    };
    arabic: string;
    english: string;
    on: string;
    off: string;
    windowsDefault: string;
    /** Placeholder: {n}. */
    millimetres: string;
    /** Placeholder: {n}. */
    empty: string;
    recoveryCodeMade: string;
    passwordRecovered: string;
    productRemoved: string;
    productTurnedOff: string;
    variantRemoved: string;
    variantTurnedOff: string;
    drawerOpened: string;
    drawerOpenedWithDifference: string;
    drawerClosed: string;
    cashMoved: string;
    cashAdded: string;
    cashRemoved: string;
    searchPlaceholder: string;
    /** Placeholder: {reason}. */
    reason: string;
    customerAdded: string;
    /** Placeholders: {label}, {from}, {to}. */
    drawerCountFixed: string;
    wrongPassword: string;
    /** Placeholders: {label}, and {seconds}: the phrase from `durations.seconds`. */
    wrongPasswordWait: string;
    formatAmount: (wire: string) => string;
  };
  settingsPage: {
    ownerOnly: string;
    shopTitle: string;
    printTitle: string;
    languageLabel: string;
    loadFailed: string;
    /** In the Save bar while something is changed and not saved. */
    unsaved: string;
    discard: string;
    /** The question before a currency change when the shop already has sales. */
    currencyTitle: string;
    currencyWarning: string;
    currencyConfirm: string;
    idleTitle: string;
    idleSwitch: string;
    idleLabel: string;
    idleHint: string;
    idleOffWarning: string;
    timeTitle: string;
    timeZoneLabel: string;
    timeZoneHint: string;
    dayEndsLabel: string;
    dayEndsHint: string;
  };
  printing: {
    printer: string;
    windowsDefault: string;
    paperWidth: string;
    width58: string;
    width80: string;
    test: string;
    saveBeforeTest: string;
    preview: string;
    printerMissing: string;
    printFailed: string;
    saleSaved: string;
    paymentSaved: string;
    tryAgain: string;
  };
  products: {
    allCategories: string;
    forceDeleteConfirm: string;
    variants: string;
    addVariant: string;
    /** Under the sizes heading of the product form. */
    sizeHint: string;
    needsSizeToTurnOn: string;
  };
  /** The product form: field errors and the "sold before" questions. */
  productForm: {
    required: string;
    price_required: string;
    price_not_number: string;
    price_too_many_decimals: string;
    price_not_positive: string;
    price_too_big: string;
    need_one: string;
    need_active: string;
    lastSize: string;
    sizeOff: string;
    sizeForSale: string;
    protectedConfirm: string;
    protectedDone: string;
    hideAction: string;
    productProtectedConfirm: string;
    productHidden: string;
  };
  sales: {
    allProducts: string;
    pickerSearch: string;
    cartTitle: string;
    emptyCart: string;
    cartCleared: string;
    undoClear: string;
    subtotal: string;
    total: string;
    lastSale: string;
    chooseVariant: string;
    showAll: string;
    showLess: string;
    settingsFailed: string;
    pricesChanged: string;
    notSellable: string;
    checking: string;
    unavailable: string;
    cashReceived: string;
    change: string;
    invalidPaid: string;
    payBlockedPending: string;
    outsideShift: string;
    drawerClosed: string;
    drawerClosedHint: string;
    openDrawer: string;
    goToProducts: string;
  };
  accounts: {
    search: string;
    new: string;
    /** The button that saves the new-customer form. `duplicateWarning` names it. */
    saveNew: string;
    edit: string;
    merge: string;
    phone: string;
    note: string;
    limit: string;
    pick: string;
    mergeTarget: string;
    move: string;
    reverse: string;
    reversed: string;
    destination: string;
    reason: string;
    confirmReverse: string;
    confirmMerge: string;
    /** Placeholder: {names}. */
    duplicateWarning: string;
  };
  checkout: {
    title: string;
    payLater: string;
    partNow: string;
    cardHint: string;
    received: string;
    handedOver: string;
    goesOnAccount: string;
    short: string;
    amountPaid: string;
    partNotLess: string;
    customerName: string;
    customerRequired: string;
    owes: string;
  };
  debts: {
    title: string;
    totalOwed: string;
    searchPlaceholder: string;
    addDebt: string;
    editDebt: string;
    deleteDebt: string;
    deleteConfirm: string;
    deleteBlocked: string;
    recordPayment: string;
    paymentAmount: string;
    statement: string;
    creditHistory: string;
    paymentHistory: string;
    manualDebt: string;
    notes: string;
    saleLink: string;
    saleLinkedAmount: string;
    checking: string;
    invalidAmount: string;
    /** Under the amount box after "Pay all" filled the largest one payment can be. `{amount}` is that largest amount. */
    payInFullCapped: string;
    /** The notice after a customer payment is saved. `{amount}` is what was paid. */
    paymentSaved: string;
    printReceipt: string;
    moveSearchHint: string;
    clearedByReturn: string;
    /** Before what is still owed on one debt, and before its original amount when the two differ. */
    left: string;
    ofAmount: string;
    /** Before how many of a line of goods came back. */
    returnedSome: string;
  };
  payments: {
    kindSale: string;
    kindDebtPayment: string;
    related: string;
  };
  register: {
    title: string;
    openRegister: string;
    closeRegister: string;
    openingFloat: string;
    lastCounted: string;
    openingDifference: string;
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
    closeSuccess: string;
    alreadyOpen: string;
    receiptTitle: string;
    printClose: string;
    history: string;
    movements: string;
    openNote: string;
    closeNote: string;
    confirmClose: string;
    countedHint: string;
    surplus: string;
    shortage: string;
    balanced: string;
    invalidAmount: string;
    missingAmount: string;
    missingReason: string;
    session: string;
    openedAt: string;
    closedAt: string;
    opening: string;
    counted: string;
    expected: string;
    kind: string;
    lastSession: string;
    checking: string;
    shouldHave: string;
    /** Placeholders: {start} {sales} {debts} {cashIn} {cashOut}. */
    shouldHaveFormula: string;
    openedBy: string;
    closedBy: string;
    fixCount: string;
    /** Placeholder: {id}. */
    fixCountTitle: string;
    fixCountNow: string;
    fixCountNew: string;
    fixCountReason: string;
    fixCountHint: string;
    fixCountDone: string;
    expectedNow: string;
    cashOutNote: string;
    printOpenReport: string;
    openingMissing: string;
    openingSame: string;
    openingShort: string;
    openingOver: string;
    closeSame: string;
    closeShort: string;
    closeOver: string;
    cashInDone: string;
  };
  receipt: {
    title: string;
  };
  cart: {
    persistWarning: string;
    tooLarge: string;
  };
  /** Records from earlier that may or may not have been saved (the banner at the top of every page). */
  pending: {
    notSaved: string;
    saved: Record<RecordedCommand, string>;
    waiting: Record<RecordedCommand, string>;
    retry: string;
    discard: string;
    checkFailed: string;
    tryAgain: string;
    /** Another person has a request that was never confirmed. */
    others: string;
  };
  backup: {
    secondLocation: string;
    noSecondLocation: string;
    chooseLocation: string;
    clearLocation: string;
    title: string;
    hint: string;
    backupNow: string;
    saved: string;
    restore: string;
    restoreTitle: string;
    file: string;
    shopName: string;
    madeOn: string;
    unknownDate: string;
    contains: string;
    warning: string;
    confirmRestore: string;
    /** The automatic daily copies: heading, one line of help, could not load. */
    dailyCopies: string;
    dailyCopiesHint: string;
    dailyCopiesFailed: string;
    /** The owner's reminder while the only copies are on this PC. */
    onlyThisPc: string;
    remindLater: string;
    locationChosen: string;
    /** When the last automatic copy was made: on this PC, or in the second folder. */
    lastCopy: string;
    lastSecondCopy: string;
    neverCopied: string;
  };
  pageDescription: {
    history: string;
    register: string;
    reports: string;
  };
  /** Localized messages for API errors. */
  errors: ErrorMessages;
  /** The first-run screen: a new shop, or bringing in the old shop data. */
  setup: {
    title: string;
    intro: string;
    newShop: string;
    newShopHint: string;
    importOld: string;
    importHint: string;
    back: string;
    language: string;
    ownerUsername: string;
    createShop: string;
    importTitle: string;
    ownerLoginHint: string;
    emptyPasswordNote: string;
    importConfirm: string;
    restoreBackup: string;
    restoreHint: string;
    restoreWarning: string;
    /** One message per problem `validateNewShop` can report. */
    errors: {
      required: string;
      invalid: string;
      too_short: string;
      mismatch: string;
      /** The next four are the core's refusals; the users page says `bad_username` too. */
      bad_username: string;
      shop_name_long: string;
      currency_long: string;
      password_long: string;
    };
  };
  /** What a chosen old-data or backup file contains (shared by setup, recovery and the backup panel). */
  candidate: {
    staffChangesTitle: string;
    staffComparisonUnavailable: string;
    confirmStaffChanges: string;
    staffChanges: Record<(typeof staffAccessChange)['options'][number], string>;
    countsTitle: string;
    unknownCount: string;
    details: string;
    staff: string;
    counts: Record<CandidateCountKey, string>;
    warningsTitle: string;
    unknownWarning: string;
    warningsHint: string;
    warnings: Record<CandidateWarningCode, string>;
  };
  /** The Recovery screen. The reason keys are the texts from `recoveryMessageKey`; the rest is the screen itself. */
  recovery: Record<RecoveryReason, string> & {
    title: string;
    generic: string;
    tryAgain: string;
    stillBroken: string;
    restoreUsb: string;
    ownerHint: string;
    confirmRestore: string;
  };
}

export type PageId =
  | 'sales'
  | 'products'
  | 'history'
  | 'register'
  | 'debts'
  | 'reports'
  | 'users'
  | 'settings'
  | 'failureLog';

export type NavGroup = 'daily' | 'credit' | 'manage';

export const NAV_GROUPS: Record<PageId, NavGroup> = {
  sales: 'daily',
  products: 'daily',
  history: 'daily',
  register: 'daily',
  debts: 'credit',
  reports: 'manage',
  users: 'manage',
  settings: 'manage',
  failureLog: 'manage',
};

export const NAV_GROUP_ORDER: NavGroup[] = ['daily', 'credit', 'manage'];

export const PAGE_IDS: PageId[] = [
  'sales',
  'products',
  'history',
  'register',
  'debts',
  'reports',
  'users',
  'settings',
  'failureLog',
];

// Staff and reports are the owner's (spec: "See sales", "Add or change staff").
const OWNER_ONLY_PAGES: PageId[] = ['users', 'reports'];

export function canOpenPage(page: PageId, role: PosUser['role']): boolean {
  return role === 'admin' || !OWNER_ONLY_PAGES.includes(page);
}
