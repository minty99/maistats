import { useEffect, useState } from 'react';

interface JacketProps {
  jacketUrl: string | null;
  title: string;
  className?: string;
}

export function Jacket({ jacketUrl, title, className }: JacketProps) {
  const jacketClassName = ['jacket', className].filter(Boolean).join(' ');
  const jacketFrameClassName = ['jacket-frame', className ? `${className}-frame` : null]
    .filter(Boolean)
    .join(' ');
  const [hasLoaded, setHasLoaded] = useState(false);
  const [hasError, setHasError] = useState(false);

  useEffect(() => {
    setHasLoaded(false);
    setHasError(false);
  }, [jacketUrl]);

  if (!jacketUrl || hasError) {
    return <div className={`${jacketClassName} fallback`}>{title.slice(0, 1).toUpperCase()}</div>;
  }

  return (
    <div className={jacketFrameClassName}>
      {!hasLoaded ? (
        <div className={`${jacketClassName} fallback`}>{title.slice(0, 1).toUpperCase()}</div>
      ) : null}
      <img
        className={`${jacketClassName} jacket-image${hasLoaded ? ' loaded' : ''}`}
        src={jacketUrl}
        alt={`${title} jacket`}
        loading="lazy"
        decoding="async"
        referrerPolicy="no-referrer"
        onLoad={() => setHasLoaded(true)}
        onError={() => setHasError(true)}
      />
    </div>
  );
}
