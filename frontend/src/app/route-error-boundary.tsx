import { Component, type ReactNode } from 'react'
import { ErrorBlock } from '@/components/page'

type Props = {
  pathname: string
  onRetry?: () => void
  children: ReactNode
}

type State = { failed: boolean; pathname: string }

export class RouteErrorBoundary extends Component<Props, State> {
  state: State = { failed: false, pathname: this.props.pathname }

  static getDerivedStateFromError(): Partial<State> {
    return { failed: true }
  }

  static getDerivedStateFromProps(props: Props, state: State): Partial<State> | null {
    return props.pathname === state.pathname ? null : { failed: false, pathname: props.pathname }
  }

  render() {
    if (!this.state.failed) return this.props.children
    return <ErrorBlock error={undefined} onRetry={this.props.onRetry ?? (() => window.location.reload())} />
  }
}
