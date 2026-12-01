const PROLOG = /^<\?xml[^>]*\?>\s*<!DOCTYPE[^>]*>/;

const content = (plist: string) =>
	plist.trim().replace(PROLOG, "").trim().replace(/>\s+</g, "><");

export const sameEntitlements = ({
	signed,
	allowed,
}: {
	signed: string;
	allowed: string;
}) => content(signed) === content(allowed);
