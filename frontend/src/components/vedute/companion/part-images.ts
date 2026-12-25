const files = import.meta.glob<string>('../../../assets/companion-parts/*.webp', { eager: true, import: 'default', query: '?url' })

/** The thumbnail of a part, or undefined when a newer backend offers one this version does not have. */
export const partImage = (id: string) => files[`../../../assets/companion-parts/${id}.webp`]
