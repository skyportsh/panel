import { router, useForm } from '@inertiajs/react';
import { KeyRound, Plus, Trash2 } from 'lucide-react';
import { useState } from 'react';
import ConfirmPasswordDialog from '@/components/confirm-password-dialog';
import Heading from '@/components/heading';
import InputError from '@/components/input-error';
import {
    AlertDialog,
    AlertDialogAction,
    AlertDialogCancel,
    AlertDialogContent,
    AlertDialogDescription,
    AlertDialogFooter,
    AlertDialogHeader,
    AlertDialogTitle,
} from '@/components/ui/alert-dialog';
import { Button } from '@/components/ui/button';
import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogHeader,
    DialogTitle,
} from '@/components/ui/dialog';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { toast } from '@/components/ui/sonner';
import { Spinner } from '@/components/ui/spinner';
import { formatDate } from '@/lib/format';
import { passwordIsConfirmed } from '@/lib/password-confirmation';
import { destroy, store } from '@/routes/ssh-keys';

export type SshKey = {
    id: number;
    name: string;
    fingerprint: string;
    algorithm: string;
    created_at: string | null;
};

const ALGORITHM_LABELS: Record<string, string> = {
    'ssh-ed25519': 'Ed25519',
    'sk-ssh-ed25519@openssh.com': 'Ed25519 (security key)',
    'ssh-rsa': 'RSA',
    'ecdsa-sha2-nistp256': 'ECDSA P-256',
    'ecdsa-sha2-nistp384': 'ECDSA P-384',
    'ecdsa-sha2-nistp521': 'ECDSA P-521',
};

/** The SSH keys a user can log in to SFTP with, on the security settings page. */
export default function SshKeysSection({ keys }: { keys: SshKey[] }) {
    const [adding, setAdding] = useState(false);
    const [removing, setRemoving] = useState<SshKey | null>(null);
    const [working, setWorking] = useState(false);
    const [awaitingPassword, setAwaitingPassword] = useState<
        (() => void) | null
    >(null);
    const form = useForm({ name: '', public_key: '' });

    /** Runs `action` once the session has a recent password confirmation. */
    const withPassword = async (action: () => void) => {
        if (await passwordIsConfirmed()) {
            action();
        } else {
            setAwaitingPassword(() => action);
        }
    };

    const submit = () =>
        form.post(store.url(), {
            preserveScroll: true,
            onSuccess: () => {
                form.reset();
                setAdding(false);
            },
        });

    const remove = (key: SshKey) =>
        router.delete(destroy.url(key.id), {
            preserveScroll: true,
            onStart: () => setWorking(true),
            onFinish: () => {
                setWorking(false);
                setRemoving(null);
            },
            onError: (errors) =>
                Object.values(errors).forEach((message) =>
                    toast.error(message),
                ),
        });

    return (
        <div className="space-y-6">
            <Heading
                variant="small"
                title="SSH keys"
                description="Log in to your servers over SFTP with a key instead of your password"
            />

            <div className="space-y-3">
                <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-border/70 p-4">
                    <div className="space-y-1">
                        <p className="text-sm font-medium">Saved keys</p>
                        <p className="text-sm text-muted-foreground">
                            {keys.length > 0
                                ? 'Any of these keys can log in to your servers over SFTP.'
                                : 'No SSH keys added yet.'}
                        </p>
                    </div>

                    <Button type="button" onClick={() => setAdding(true)}>
                        <Plus />
                        Add SSH key
                    </Button>
                </div>

                {keys.map((key) => (
                    <div
                        key={key.id}
                        className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-border/70 p-4"
                    >
                        <div className="flex min-w-0 items-start gap-3">
                            <span className="mt-0.5 flex size-8 shrink-0 items-center justify-center rounded-md bg-muted text-muted-foreground">
                                <KeyRound className="size-4" />
                            </span>
                            <div className="min-w-0 space-y-0.5">
                                <p className="font-medium">{key.name}</p>
                                <p className="truncate font-mono text-xs text-muted-foreground">
                                    {key.fingerprint}
                                </p>
                                <p className="text-xs text-muted-foreground">
                                    {ALGORITHM_LABELS[key.algorithm] ??
                                        key.algorithm}
                                    {key.created_at &&
                                        ` · Added ${formatDate(key.created_at)}`}
                                </p>
                            </div>
                        </div>

                        <Button
                            type="button"
                            variant="outline"
                            onClick={() => setRemoving(key)}
                        >
                            <Trash2 />
                            Remove
                        </Button>
                    </div>
                ))}
            </div>

            <Dialog
                open={adding}
                onOpenChange={(open) => {
                    if (!open) {
                        setAdding(false);
                        form.clearErrors();
                    }
                }}
            >
                <DialogContent className="sm:max-w-lg">
                    <DialogHeader>
                        <DialogTitle>Add SSH key</DialogTitle>
                        <DialogDescription>
                            Paste a public key, such as the contents of{' '}
                            <code className="font-mono">
                                ~/.ssh/id_ed25519.pub
                            </code>
                            . Ed25519, ECDSA and RSA (2048 bits or more) keys
                            work.
                        </DialogDescription>
                    </DialogHeader>

                    <form
                        className="space-y-4"
                        onSubmit={(event) => {
                            event.preventDefault();
                            void withPassword(submit);
                        }}
                    >
                        <div className="grid gap-2">
                            <Label htmlFor="ssh-key-name">Name</Label>
                            <Input
                                id="ssh-key-name"
                                value={form.data.name}
                                onChange={(event) =>
                                    form.setData('name', event.target.value)
                                }
                                placeholder="Work laptop"
                                required
                            />
                            <InputError message={form.errors.name} />
                        </div>
                        <div className="grid gap-2">
                            <Label htmlFor="ssh-key-public-key">
                                Public key
                            </Label>
                            <textarea
                                id="ssh-key-public-key"
                                value={form.data.public_key}
                                onChange={(event) =>
                                    form.setData(
                                        'public_key',
                                        event.target.value,
                                    )
                                }
                                placeholder="ssh-ed25519 AAAA… you@example"
                                rows={4}
                                spellCheck={false}
                                required
                                className="w-full resize-none rounded-md border border-input bg-transparent px-3 py-2 font-mono text-xs break-all shadow-xs outline-none placeholder:text-muted-foreground focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50"
                            />
                            <InputError message={form.errors.public_key} />
                        </div>
                        <div className="flex justify-end">
                            <Button type="submit" disabled={form.processing}>
                                {form.processing && <Spinner />}
                                Add key
                            </Button>
                        </div>
                    </form>
                </DialogContent>
            </Dialog>

            <AlertDialog
                open={removing !== null}
                onOpenChange={(open) => {
                    if (!open && !working) {
                        setRemoving(null);
                    }
                }}
            >
                <AlertDialogContent>
                    <AlertDialogHeader>
                        <AlertDialogTitle>
                            Remove this SSH key?
                        </AlertDialogTitle>
                        <AlertDialogDescription>
                            {removing
                                ? `"${removing.name}" will no longer log in to SFTP. Sessions already open stay open until they disconnect.`
                                : ''}
                        </AlertDialogDescription>
                    </AlertDialogHeader>
                    <AlertDialogFooter>
                        <AlertDialogCancel disabled={working}>
                            Cancel
                        </AlertDialogCancel>
                        <AlertDialogAction
                            className="bg-destructive text-white hover:bg-destructive/90"
                            disabled={working}
                            onClick={(event) => {
                                event.preventDefault();
                                const key = removing;

                                if (key) {
                                    void withPassword(() => remove(key));
                                }
                            }}
                        >
                            {working && <Spinner />}
                            Remove key
                        </AlertDialogAction>
                    </AlertDialogFooter>
                </AlertDialogContent>
            </AlertDialog>

            <ConfirmPasswordDialog
                open={awaitingPassword !== null}
                description="SSH keys can log in to your servers. Confirm your password to continue."
                onOpenChange={(open) => {
                    if (!open) {
                        setAwaitingPassword(null);
                    }
                }}
                onConfirmed={() => {
                    const action = awaitingPassword;

                    setAwaitingPassword(null);
                    action?.();
                }}
            />
        </div>
    );
}
