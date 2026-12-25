// What the app gives the 2D plan editor.
import type { Home, Id } from '../lib/types'

export interface PlanEditorProps {
  home: Home
  /** Called once per finished gesture or command with the whole next document. Undo history lives in the editor. */
  onChange: (next: Home) => void
  levelId: Id
  onLevel: (id: Id) => void
  /** Set-up shows a gentler first-run hint and no device tools. */
  firstRun?: boolean
  /** Opens with what stands outside: the fence, gazebos, ponds. */
  yard?: boolean
}
