// Spinner and a fading image.

import { useEffect, useLayoutEffect, useRef, useState, type ImgHTMLAttributes } from 'react'

const SPINNER_DELAY_MS = 100

export function Spinner() {
  const [visible, setVisible] = useState(false)
  useEffect(() => {
    const timer = window.setTimeout(() => setVisible(true), SPINNER_DELAY_MS)
    return () => window.clearTimeout(timer)
  }, [])
  return visible ? <span className="img-spinner" role="presentation" aria-hidden="true" /> : null
}

export function FadeImg({ className, onLoad, onError, ...rest }: ImgHTMLAttributes<HTMLImageElement>) {
  const ref = useRef<HTMLImageElement>(null)
  const [state, setState] = useState<'loading' | 'ready' | 'error'>('loading')
  useLayoutEffect(() => {
    const image = ref.current
    if (image?.complete && image.naturalWidth > 0) setState('ready')
  }, [])
  return <>
    <img {...rest} ref={ref} className={(className ? className + ' ' : '') + 'fade-img' + (state === 'ready' ? ' ready' : '')}
      onLoad={event => { setState('ready'); onLoad?.(event) }}
      onError={event => { setState('error'); onError?.(event) }} />
    {state === 'loading' && <Spinner />}
  </>
}
