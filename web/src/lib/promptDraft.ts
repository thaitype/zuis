import { read, write } from './storage'

const key = (bot: string) => `zuis-prompt-draft:${bot}`

export const loadDraft = (bot: string): string => read(key(bot)) ?? ''
export const saveDraft = (bot: string, text: string): void => write(key(bot), text || null)
