import { lazyPage } from '@/app/lazy-page'

export const ConversationPage = lazyPage(() => import('@/features/chat/conversation-page'), 'ConversationPage')
export const ArgumentTreePage = lazyPage(() => import('@/features/chat/argument-tree-page'), 'ArgumentTreePage')
