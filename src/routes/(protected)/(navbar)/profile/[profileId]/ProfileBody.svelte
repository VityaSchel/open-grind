<script lang="ts">
	import CameraIcon from "phosphor-svelte/lib/CameraIcon";
	import EyesIcon from "phosphor-svelte/lib/EyesIcon";
	import GlobeStandIcon from "phosphor-svelte/lib/GlobeStandIcon";
	import HeartbeatIcon from "phosphor-svelte/lib/HeartbeatIcon";
	import HouseIcon from "phosphor-svelte/lib/HouseIcon";
	import SyringeIcon from "phosphor-svelte/lib/SyringeIcon";
	import UsersIcon from "phosphor-svelte/lib/UsersIcon";
	import UsersThreeIcon from "phosphor-svelte/lib/UsersThreeIcon";

	import { childSafetyReportShown } from "#lib/components/report/child-safety.ts";
	import ChildSafetyReportButton from "#lib/components/report/ChildSafetyReportButton.svelte";
	import ReportSheet from "#lib/components/report/ReportSheet.svelte";
	import { t } from "#lib/i18n/index.ts";
	import {
		acceptNSFWPics,
		ethnicities,
		healthPracticeLabels,
		hivStatusLabels,
		lookingForAfterLabel,
		meetAt as meetAtLabels,
		relationshipStatuses,
		tribes,
		tribesAfterLabel,
		vaccines as vaccineLabels,
	} from "#lib/model/users/profiles.ts";
	import AboutMe from "./AboutMe.svelte";
	import CreationEstimate from "./CreationEstimate.svelte";
	import Distance from "./Distance.svelte";
	import Genders from "./fields/GendersPronouns.svelte";
	import HivStatusIcon from "./fields/HivStatusIcon.svelte";
	import LastTested from "./fields/LastTested.svelte";
	import LookupField from "./fields/LookupField.svelte";
	import Socials from "./fields/Socials.svelte";
	import Height from "./HeightWeightBodyType.svelte";
	import NewBadge from "./NewBadge.svelte";
	import OnlineStatus from "./OnlineStatus.svelte";
	import type { ProfileState } from "./profile-state.svelte";
	import ProfileHeading from "./ProfileHeading.svelte";
	import ProfileSection from "./ProfileSection.svelte";
	import ProfileTags from "./ProfileTags.svelte";
	import ProfileRightNowPost from "./right-now-post/ProfileRightNowPost.svelte";
	import RightNowBadge from "./RightNowBadge.svelte";
	import SexualPosition from "./SexualPosition.svelte";

	let { profileState }: { profileState: ProfileState } = $props();

	const profile = $derived(profileState.profile);
	const ourProfile = $derived(profileState.isOurProfile);

	let childSafetyReportOpen = $state(false);
</script>

{#if profile}
	{@const {
		displayName,
		age,
		onlineUntil,
		seen,
		isVisiting,
		distance,
		rightNow,
		isNew,
		sexualPosition,
		height,
		weight,
		bodyType,
		profileTags,
		aboutMe,
		genders,
		pronouns,
		ethnicity,
		relationshipStatus,
		grindrTribes,
		tribesImInto,
		lookingFor,
		meetAt,
		nsfw,
		hivStatus,
		lastTestedDate: lastTestedDateValue,
		vaccines,
		sexualHealth: sexualHealthValue,
		socialNetworks,
	} = profile}
	<div
		class={[
			"flex flex-col p-4",
			{ "pb-24": ourProfile, "pb-40": !ourProfile },
		]}
	>
		<ProfileHeading {displayName} {age} />
		<div
			data-slot="profile-status-row"
			class="mt-1 flex flex-wrap items-center gap-x-3 gap-y-1 text-sm"
		>
			<OnlineStatus
				onlineUntil={onlineUntil ?? null}
				{seen}
				self={ourProfile}
				{isVisiting}
			/>
			<Distance {distance} />
			<RightNowBadge status={rightNow} />
			<NewBadge {isNew} />
		</div>
		{#if sexualPosition !== null || height !== null || weight !== null || bodyType !== null}
			<div
				class="mt-2 flex flex-wrap items-center gap-x-3 gap-y-1.5 text-sm"
			>
				{#if sexualPosition !== null && sexualPosition !== undefined}
					<SexualPosition {sexualPosition} />
				{/if}
				<Height {height} {weight} {bodyType} />
			</div>
		{/if}
		{#if !ourProfile && childSafetyReportShown()}
			<ChildSafetyReportButton
				class="mt-4"
				onclick={() => (childSafetyReportOpen = true)}
			/>
			<ReportSheet
				bind:open={childSafetyReportOpen}
				target={{ kind: "profile", profileId: profile.profileId }}
				initialReason="UNDERAGE"
			/>
		{/if}
		{#if profileState.rightNowPost !== null}
			<ProfileRightNowPost
				post={profileState.rightNowPost}
				own={ourProfile}
				{displayName}
				onlineUntil={onlineUntil ?? null}
				distance={distance ?? undefined}
			/>
		{/if}
		<ProfileTags tags={profileTags} />
		{#if aboutMe !== null}
			<AboutMe>{aboutMe}</AboutMe>
		{/if}
		<ProfileSection title={t("common.profileSections.stats")}>
			<Genders {genders} {pronouns} />
			<LookupField
				icon={UsersThreeIcon}
				value={grindrTribes}
				options={tribes}
			/>
			<LookupField
				icon={GlobeStandIcon}
				value={ethnicity}
				options={ethnicities}
			/>
			<LookupField
				icon={UsersIcon}
				value={relationshipStatus}
				options={relationshipStatuses}
			/>
		</ProfileSection>
		<ProfileSection title={t("common.profileSections.expectations")}>
			<LookupField
				icon={UsersThreeIcon}
				label={t("profile.fields.imInto")}
				value={tribesImInto}
				options={tribesAfterLabel}
			/>
			<LookupField
				icon={EyesIcon}
				weight="fill"
				label={t("profile.fields.lookingFor")}
				value={lookingFor}
				options={lookingForAfterLabel}
			/>
			<LookupField
				icon={HouseIcon}
				label={t("profile.fields.meetAt")}
				value={meetAt}
				options={meetAtLabels}
			/>
			<LookupField
				icon={CameraIcon}
				label={t("profile.fields.acceptNsfwPics")}
				value={nsfw}
				options={acceptNSFWPics}
			/>
		</ProfileSection>
		<ProfileSection title={t("common.profileSections.health")}>
			<LookupField
				icon={HivStatusIcon}
				label={t("profile.fields.hivStatus")}
				value={hivStatus}
				options={hivStatusLabels}
			/>
			<LastTested lastTestedDate={lastTestedDateValue} />
			<LookupField
				icon={SyringeIcon}
				label={t("profile.fields.vaccinatedFor")}
				value={vaccines}
				options={vaccineLabels}
			/>
			<LookupField
				icon={HeartbeatIcon}
				label={t("common.profileFields.healthPractices")}
				value={sexualHealthValue}
				options={healthPracticeLabels}
			/>
		</ProfileSection>
		<ProfileSection title={t("common.profileSections.socials")}>
			<Socials socials={socialNetworks} />
		</ProfileSection>
		<CreationEstimate profileId={profileState.profileId} />
	</div>
{/if}
