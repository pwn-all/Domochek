import { same } from '../lib/geometry'
import type { Home } from '../lib/types'

const CAP = 100

/** Undo over whole documents. The parent owns `home`; this only remembers what it was. */
export class History {
  private past: Home[] = []
  private future: Home[] = []
  /** The document we believe the parent holds. */
  private known: Home
  /** We sent a document up and have not seen the parent's answer yet. */
  private sent = false

  constructor(home: Home, private emit: (next: Home) => void) {
    this.known = home
  }

  /** Call whenever the parent hands down `home`. A document we did not ask for is an outside edit: it becomes
   *  an undo step of its own. The parent's (possibly normalised) answer to our own change does not. */
  sync(home: Home, emit: (next: Home) => void) {
    this.emit = emit
    // After a reconnect the same plan comes as another object.
    if (!this.sent && !same(home, this.known)) this.push()
    this.known = home
    this.sent = false
  }

  commit(next: Home) {
    // An arrow key that moves nothing makes a new document all the same.
    if (same(next, this.known)) return
    this.push()
    this.send(next)
  }

  undo() {
    const prev = this.past.pop()
    if (!prev) return
    this.future.push(this.known)
    this.send(prev)
  }

  redo() {
    const next = this.future.pop()
    if (!next) return
    this.past.push(this.known)
    this.send(next)
  }

  get canUndo() { return this.past.length > 0 }
  get canRedo() { return this.future.length > 0 }

  private push() {
    this.past.push(this.known)
    if (this.past.length > CAP) this.past.shift()
    this.future = []
  }

  private send(home: Home) {
    this.known = home
    this.sent = true
    this.emit(home)
  }
}
