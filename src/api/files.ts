// The files a session presented or names, for its cards, its list and the file preview: looked up,
// listed and read here for a session on this machine (the app's own commands, app_commands.rs), and
// for one on another machine asked of it by where its conversation names each (calls.rs,
// actions/files.rs), a file coming whole into a folder here first.

import { convertFileSrc } from '@tauri-apps/api/core';
import type { FileAt, FileEntry, FileText, FolderList, FolderTree, PageFrom, Pulled, SessionFiles } from '../types';
import { appCall, inPreview, inTauri, serverCall } from './core';

/** Whose files they are: the session's `key`, `away` when it's on another machine, and the
 *  folders here a path written without its start is taken from. */
export interface FilesFrom {
  key: string | null;
  away: boolean;
  roots: string[];
}

/** The most one look asks about (api/files.rs `FILE_STATS_MAX`). */
export const LOOKS_AT_ONCE = 200;

/** All a session presented to you, on whichever machine it is. */
export async function sessionFiles(key: string): Promise<SessionFiles> {
  if (!inTauri) return { bundles: [] };
  return (await serverCall('session_files', { key })) ?? { bundles: [] };
}

/** What each file is, null for one that isn't there or that its session doesn't name. */
export async function lookFiles(from: FilesFrom, files: FileAt[]): Promise<(FileEntry | null)[]> {
  if (!inTauri) return files.map(() => null);
  if (from.away) return serverCall('session_file_stat', { key: from.key ?? '', files });
  return appCall('file_look', { roots: from.roots, files });
}

/** What's in a folder. One macOS asks about says so (`folder.protected`) until `asked`. */
export async function listFolder(from: FilesFrom, at: FileAt, asked: boolean): Promise<FolderList> {
  if (from.away) return serverCall('session_folder', { key: from.key ?? '', at, asked });
  return appCall('file_folder', { roots: from.roots, at, asked });
}

/** All that's under a folder, by name, for the filter over it. */
export async function folderTree(from: FilesFrom, at: FileAt, asked: boolean): Promise<FolderTree> {
  if (from.away) return serverCall('session_folder_tree', { key: from.key ?? '', at, asked });
  return appCall('file_folder_tree', { roots: from.roots, at, asked });
}

/** The next part of a file on another machine: how far it has come, and where it is here once
 *  it's whole. */
export async function pullFile(key: string, at: FileAt, asked: boolean): Promise<Pulled> {
  return serverCall('session_file_pull', { key, at, asked });
}

/** A file's text, by its path here. */
export async function fileText(path: string, asked: boolean): Promise<FileText> {
  return appCall('file_text', { path, asked });
}

/** A PDF's raw bytes, by its path here (sentfiles.rs `read_pdf`). */
export async function filePdf(path: string, asked: boolean): Promise<Uint8Array> {
  const bytes = await appCall('file_pdf', { path, asked });
  return bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes);
}

/** Where a frame loads an HTML page from, with all it names beside it (filepage.rs): `path` is the
 *  page here, `from` where to look for the assets it names. */
export async function pageUrl(path: string, asked: boolean, from: PageFrom): Promise<string> {
  const token = await appCall('file_page', { path, asked, from });
  // Keep the token when the browser resolves ../. The browser preview already has real folders.
  return inPreview ? `./files${encodeURI(path)}` : `${convertFileSrc(token, 'codealong-page')}/.page/`;
}

/** Asks for a folder and saves a copy of each file there; the folder, or null when none was picked. */
export async function saveCopies(files: string[]): Promise<string | null> {
  return appCall('save_copies', { files });
}
