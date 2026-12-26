// Facts shown in Help → About. The version comes from the app itself (the
// workspace Cargo.toml), so it isn't repeated here.

export const APP_NAME = 'Lensfun Manager'
export const AUTHOR = 'Rob Brown'
export const REPO_URL = 'https://github.com/brownphotographic/LensfunManager'
export const LICENSE_NAME = 'GNU General Public License, version 3 or later'

/** The windows opened from the menu bar. */
export type Dialog = 'setup' | 'guide' | 'about' | 'license'

export interface Menu {
  label: string
  items: { label: string; dialog: Dialog; shortcut?: string }[]
}

export const MENUS: Menu[] = [
  { label: 'Setup', items: [{ label: 'Setup & permissions…', dialog: 'setup' }] },
  {
    label: 'Help',
    items: [
      { label: 'User guide', dialog: 'guide', shortcut: 'F1' },
      { label: 'License', dialog: 'license' },
      { label: `About ${APP_NAME}`, dialog: 'about' },
    ],
  },
]
