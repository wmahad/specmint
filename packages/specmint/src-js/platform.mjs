const SUPPORTED = {
  "darwin-arm64": ["darwin", "arm64"],
  "darwin-x64": ["darwin", "x64"],
  "linux-x64-gnu": ["linux", "x64"],
  "linux-arm64-gnu": ["linux", "arm64"],
  "win32-x64-msvc": ["win32", "x64"],
};

export function platformArchString() {
  const { platform, arch } = process;
  for (const [key, [p, a]] of Object.entries(SUPPORTED)) {
    if (p === platform && a === arch) return key;
  }
  return null;
}

export function nodeFileName(binaryName, target) {
  return `${binaryName}.${target}.node`;
}
