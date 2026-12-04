import { invoke } from '@tauri-apps/api/core';
import type {
  Decision,
  LineSide,
  MrKey,
  OpenMr,
  PendingComment,
  Progress,
  RecentMr,
  SettingsView,
} from './types';

export const api = {
  getSettings: () => invoke<SettingsView>('get_settings'),
  saveSettings: (serverUrl: string, token: string | null) =>
    invoke<void>('save_settings', { serverUrl, token }),
  openMr: (url: string) => invoke<OpenMr>('open_mr', { url }),
  recent: () => invoke<RecentMr[]>('recent'),
  setReviewed: (key: MrKey, changeId: string, reviewed: boolean) =>
    invoke<Progress>('set_reviewed', { key, changeId, reviewed }),
  listComments: (key: MrKey) => invoke<PendingComment[]>('list_comments', { key }),
  addLineComment: (key: MrKey, changeId: string, side: LineSide, line: number, body: string) =>
    invoke<number>('add_line_comment', { key, changeId, side, line, body }),
  setGeneralComment: (key: MrKey, body: string) =>
    invoke<void>('set_general_comment', { key, body }),
  editComment: (id: number, body: string) => invoke<void>('edit_comment', { id, body }),
  deleteComment: (id: number) => invoke<void>('delete_comment', { id }),
  submit: (key: MrKey, decision: Decision) => invoke<void>('submit', { key, decision }),
  readFile: (key: MrKey, path: string) => invoke<string>('read_file', { key, path }),
};

/** Turns whatever a failed command threw into a sentence for the screen. */
export function errorText(e: unknown): string {
  if (e && typeof e === 'object') {
    const { kind, message } = e as { kind?: string; message?: string };
    switch (kind) {
      case 'auth':
        return 'GitLab rejected the token (401). Check the access token in settings.';
      case 'forbidden':
        return 'The token has no access to this merge request (403).';
      case 'not_found':
        return 'Merge request not found (404). Check the link and the server URL.';
      default:
        if (message) return message;
    }
  }
  return typeof e === 'string' ? e : 'Something went wrong.';
}
