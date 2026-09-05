import { SOURCE_TYPES, type SourceInputDto } from "../api/iptv.ts";
import type { SourceType } from "./model.ts";

export interface FormField {
  name: "name" | "url" | "username" | "password";
  label: string;
  inputType: "text" | "url" | "password";
  placeholder?: string;
  autocomplete?: string;
}

export const M3U_FIELDS: readonly FormField[] = [
  { name: "name", label: "Name", inputType: "text", placeholder: "My provider" },
  {
    name: "url",
    label: "Playlist URL",
    inputType: "url",
    placeholder: "https://example.com/playlist.m3u8",
  },
];

export const XTREAM_FIELDS: readonly FormField[] = [
  { name: "name", label: "Name", inputType: "text", placeholder: "My provider" },
  { name: "url", label: "Server URL", inputType: "url", placeholder: "http://example.com:8080" },
  { name: "username", label: "Username", inputType: "text", autocomplete: "off" },
  { name: "password", label: "Password", inputType: "password", autocomplete: "new-password" },
];

export function fieldsFor(sourceType: SourceType): readonly FormField[] {
  return sourceType === SOURCE_TYPES.xtream ? XTREAM_FIELDS : M3U_FIELDS;
}

export interface SourceFormValues {
  name: string;
  url: string;
  username: string;
  password: string;
}

export type FieldErrors = Partial<Record<FormField["name"], string>>;

export type ValidationResult =
  | { isValid: true; input: SourceInputDto }
  | { isValid: false; errors: FieldErrors };

export interface ValidationOptions {
  /** When editing an Xtream source the password may stay blank to keep the current one. */
  isPasswordOptional?: boolean;
}

export function validateSourceForm(
  sourceType: SourceType,
  values: SourceFormValues,
  options: ValidationOptions = {},
): ValidationResult {
  const errors: FieldErrors = {};
  const name = values.name.trim();
  const url = values.url.trim();
  const username = values.username.trim();
  const password = values.password;

  if (name === "") errors.name = "Name is required";
  if (url === "") errors.url = "URL is required";
  else if (!isHttpUrl(url)) errors.url = "Enter a valid http or https URL";

  if (sourceType === SOURCE_TYPES.xtream) {
    if (username === "") errors.username = "Username is required";
    if (password === "" && !options.isPasswordOptional) errors.password = "Password is required";
  }

  if (Object.keys(errors).length > 0) return { isValid: false, errors };

  const input: SourceInputDto = { name, source_type: sourceType, url };
  if (sourceType === SOURCE_TYPES.xtream) {
    input.username = username;
    if (password !== "") input.password = password;
  }
  return { isValid: true, input };
}

export function isHttpUrl(value: string): boolean {
  try {
    const parsed = new URL(value);
    return parsed.protocol === "http:" || parsed.protocol === "https:";
  } catch {
    return false;
  }
}
