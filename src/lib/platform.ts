export function isLinuxDesktop(): boolean {
  const { userAgent } = navigator;
  return /Linux/i.test(userAgent) && !/Android/i.test(userAgent);
}
