export function normalizeLocaleForIntl(value) {
  const raw = typeof value === "string" ? value.trim() : "";
  if (!raw || /^(?:c|posix)(?:[.@].*)?$/i.test(raw)) return "en";

  const languageTag = raw.split("@", 1)[0].split(".", 1)[0].replaceAll("_", "-");
  try {
    return Intl.getCanonicalLocales(languageTag)[0] ?? "en";
  } catch {
    return "en";
  }
}
