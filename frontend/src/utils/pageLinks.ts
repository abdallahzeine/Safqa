import type { PrinterSettingsLink } from '../components/useDocumentPrint'

/** The ways a page can send the person to another page. */
export type PageLinks = PrinterSettingsLink & { openProducts: () => void }
