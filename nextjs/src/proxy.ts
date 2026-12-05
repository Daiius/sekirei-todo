import { NextRequest, NextResponse } from 'next/server';

// server-rs が発行するセッション cookie。https の公開オリジンでは __Host- 接頭辞が付く
// (server-rs/src/app.rs の session_cookie_name と揃える)。
// ここでは「cookie があるか」だけを見る楽観的な判定で、正否は server-rs 側が判断する。
const SESSION_COOKIES = ['__Host-sekirei.sid', 'sekirei.sid'];

export function proxy(request: NextRequest) {
  const isLoggedIn = SESSION_COOKIES.some((name) => request.cookies.has(name));
  const { pathname } = request.nextUrl;
  const isOnRoot = pathname === '/';
  const isOnTasks = pathname === '/tasks';

  if (isLoggedIn) {
    if (!isOnTasks) {
      return NextResponse.redirect(new URL('/tasks', request.nextUrl));
    }
    return NextResponse.next();
  }

  if (!isOnRoot) {
    return NextResponse.redirect(new URL('/', request.nextUrl));
  }
  return NextResponse.next();
}

export const config = {
  matcher: ['/', '/tasks'],
};
