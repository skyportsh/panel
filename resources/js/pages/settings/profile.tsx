import { Form, Head, Link, usePage } from '@inertiajs/react';
import { useEffect, useRef, useState } from 'react';
import { toast } from '@/components/ui/sonner';
import DeleteUser from '@/components/delete-user';
import Heading from '@/components/heading';
import InputError from '@/components/input-error';
import PasswordInput from '@/components/password-input';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Spinner } from '@/components/ui/spinner';
import AppLayout from '@/layouts/app-layout';
import SettingsLayout from '@/layouts/settings/layout';
import { edit, update as updateProfile } from '@/routes/profile';
import { send } from '@/routes/verification';
import type { BreadcrumbItem } from '@/types';

const breadcrumbs: BreadcrumbItem[] = [
    {
        title: 'Profile settings',
        href: edit(),
    },
];

export default function Profile({
    mustVerifyEmail = false,
    status,
}: {
    mustVerifyEmail?: boolean;
    status?: string;
}) {
    const { auth } = usePage().props;
    const [email, setEmail] = useState(auth.user.email);
    const [submitting, setSubmitting] = useState(false);
    const submitStart = useRef(0);
    const MIN_MS = 600;
    const emailChanged =
        email.trim().toLowerCase() !== auth.user.email.toLowerCase();

    useEffect(() => {
        setEmail(auth.user.email);
    }, [auth.user.email]);

    useEffect(() => {
        if (status === 'verification-link-sent') {
            toast.success('Verification link sent to your email address.');
        }
    }, [status]);

    return (
        <AppLayout breadcrumbs={breadcrumbs}>
            <Head title="Profile settings" />

            <h1 className="sr-only">Profile settings</h1>

            <SettingsLayout>
                <div className="space-y-6">
                    <Heading
                        variant="small"
                        title="Profile information"
                        description="Update your name and email address"
                    />

                    <Form
                        {...updateProfile.form()}
                        options={{ preserveScroll: true }}
                        resetOnSuccess={['current_password']}
                        onStart={() => {
                            submitStart.current = Date.now();
                            setSubmitting(true);
                        }}
                        onFinish={() => {
                            const rem =
                                MIN_MS - (Date.now() - submitStart.current);
                            setTimeout(
                                () => setSubmitting(false),
                                Math.max(0, rem),
                            );
                        }}
                        onSuccess={() => {
                            setEmail((current) => current.trim().toLowerCase());
                            toast.success('Profile saved');
                        }}
                        className="space-y-6"
                    >
                        {({ errors }) => (
                            <>
                                <div className="grid gap-2">
                                    <Label htmlFor="name">Name</Label>

                                    <Input
                                        id="name"
                                        className="mt-1 block w-full"
                                        defaultValue={auth.user.name}
                                        name="name"
                                        required
                                        autoComplete="name"
                                        placeholder="Full name"
                                    />

                                    <InputError
                                        className="mt-2"
                                        message={errors.name}
                                    />
                                </div>

                                <div className="grid gap-2">
                                    <Label htmlFor="email">Email address</Label>

                                    <Input
                                        id="email"
                                        type="email"
                                        className="mt-1 block w-full"
                                        value={email}
                                        onChange={(e) =>
                                            setEmail(e.target.value)
                                        }
                                        name="email"
                                        required
                                        autoComplete="username"
                                        placeholder="Email address"
                                    />

                                    <InputError
                                        className="mt-2"
                                        message={errors.email}
                                    />
                                </div>

                                {(emailChanged ||
                                    Boolean(errors.current_password)) && (
                                    <div className="grid gap-2">
                                        <Label htmlFor="current_password">
                                            Current password
                                        </Label>

                                        <PasswordInput
                                            id="current_password"
                                            className="mt-1 block w-full"
                                            name="current_password"
                                            required={emailChanged}
                                            autoComplete="current-password"
                                            placeholder="Current password"
                                            aria-invalid={Boolean(
                                                errors.current_password,
                                            )}
                                            aria-describedby="current-password-help"
                                        />

                                        <p
                                            id="current-password-help"
                                            className="text-xs text-muted-foreground"
                                        >
                                            Confirm your current password to
                                            change your email address.
                                        </p>

                                        <InputError
                                            className="mt-2"
                                            message={errors.current_password}
                                        />
                                    </div>
                                )}

                                <div className="flex items-center gap-4">
                                    <Button
                                        disabled={submitting}
                                        data-test="update-profile-button"
                                    >
                                        {submitting && <Spinner />}
                                        Save
                                    </Button>
                                </div>
                            </>
                        )}
                    </Form>

                    {mustVerifyEmail &&
                        auth.user.email_verified_at === null && (
                            <p className="text-sm text-muted-foreground">
                                Your email address is unverified. Server
                                invitations sent to it are only granted after
                                you verify it.{' '}
                                <Link
                                    href={send()}
                                    as="button"
                                    className="text-foreground underline decoration-neutral-300 underline-offset-4 transition-colors duration-300 ease-out hover:decoration-current! dark:decoration-neutral-500"
                                >
                                    Resend the verification email.
                                </Link>
                            </p>
                        )}
                </div>

                <DeleteUser />
            </SettingsLayout>
        </AppLayout>
    );
}
