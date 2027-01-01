/**
 * Progressive-enhancement scroll reveal action.
 *
 * Content renders fully visible in SSR and when JS is off or
 * prefers-reduced-motion is enabled. Only elements currently below the fold
 * get a brief rise-in transition when they scroll into view.
 */
export function reveal(node: HTMLElement, options: { delay?: number } = {}) {
  if (typeof window === 'undefined') return {};
  if (window.matchMedia('(prefers-reduced-motion: reduce)').matches) return {};
  if (typeof IntersectionObserver === 'undefined') return {};

  const rect = node.getBoundingClientRect();
  if (rect.top < window.innerHeight * 0.96) return {};

  const delay = options.delay ?? 0;
  node.style.opacity = '0';
  node.style.transform = 'translateY(16px)';
  node.style.transition = `opacity 520ms cubic-bezier(0.22, 1, 0.36, 1) ${delay}ms, transform 520ms cubic-bezier(0.22, 1, 0.36, 1) ${delay}ms`;
  node.style.willChange = 'opacity, transform';

  const show = () => {
    node.style.opacity = '1';
    node.style.transform = 'translateY(0)';
    window.setTimeout(() => {
      node.style.willChange = 'auto';
      node.style.transition = '';
      node.style.transform = '';
      node.style.opacity = '';
    }, 600 + delay);
  };

  const observer = new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        if (entry.isIntersecting) {
          show();
          observer.disconnect();
          break;
        }
      }
    },
    { threshold: 0, rootMargin: '0px 0px 60px 0px' },
  );

  observer.observe(node);

  return {
    destroy() {
      observer.disconnect();
    },
  };
}
