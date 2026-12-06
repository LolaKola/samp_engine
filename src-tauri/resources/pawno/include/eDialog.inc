
#define INCLUDE_VERSION 3.0


/*
		eDialog - диалоговый процессор.
		© 2016, Edwin
		
		Инклуд позволяет использовать вызов диалога в форме:
		ShowPlayerDialog(playerid, DIALOG_NAME, response, listitem, inputtext[]);
		и вызывать DIALOG_NAME напрямую, обходя перебор dialogid.
		Все названия диалогов пишутся цифрами, либо буквами без кавычек.
		
		
		Использование функций инклуда:
		
		DLG:DIALOG_NAME{цифрами/буквами без кавычек}(playerid, response, listitem, inputtext)
		DIALOG:DIALOG_NAME{цифрами/буквами без кавычек}(playerid, response, listitem, inputtext)
		E_DLG:DIALOG_NAME{цифрами/буквами без кавычек}()
		
		ShowInfoDialog(playerid, caption[], info[]); // Информационное окно
		
		OnDialogResponseError(playerid, dialogid, response, listitem, inputtext[]) // Напишет в консоль данные в случае ошибки
*/



#if defined _Pawn && defined eDialog
    #endinput
#endif



#define ShowInfoDialog(%1,%2,%3) ShowPlayerDialog(%1,0,DIALOG_STYLE_MSGBOX,%2,%3,"OK","")

forward OnDialogResponseError(playerid, dialogid, response, listitem, inputtext[]);


#define DLG:%0(%1) \
		public dia_%0(%1);	\
		public dia_%0(%1)
	
static 	dialog_id[MAX_PLAYERS],
		dialog_array[MAX_PLAYERS][36];

#define DIALOG:%1(%2)	\
		DLG:%1(%2)
		
#define E_DLG:%1()	\
		DLG:%1(playerid, response, listitem, inputtext[])


		
		
		
public OnGameModeInit()
{
	print(" ___________________________");
    printf(" eDialog v%.2f © 2016, Edwin", INCLUDE_VERSION);
	print("  Loaded.");
#if defined eDialog_OnGameModeInit
    return eDialog_OnGameModeInit();
#endif
}

#if defined _ALS_OnGameModeInit
    #undef OnGameModeInit
#else
    #define _ALS_OnGameModeInit
#endif

#define	OnGameModeInit eDialog_OnGameModeInit

#if defined eDialog_OnGameModeInit
	forward eDialog_OnGameModeInit();
#endif





public OnDialogResponse(playerid, dialogid, response, listitem, inputtext[]) {
		if(dialog_id[playerid] == dialogid)
		{
				new _func_name[36];
				strcat(_func_name, dialog_array[playerid]);
				dialog_array[playerid][0] = EOS;
				dialog_id[playerid] = 0;
				return CallRemoteFunction(_func_name, "iiis", playerid, response, listitem, (inputtext[0] == EOS) ? ("\1") : (inputtext));
		}
		return OnDialogResponseError(playerid, dialogid, response, listitem, inputtext);
}

#if defined _ALS_OnDialogResponse
    #undef OnDialogResponse
#else
    #define _ALS_OnDialogResponse
#endif

#define	OnDialogResponse eDialog_OnDialogResponse

#if defined eDialog_OnDialogResponse
	forward eDialog_OnDialogResponse(playerid, dialogid, response, listitem, inputtext[]);
#endif





stock eDialog_ShowPlayerDialog(playerid, dialog[], style, caption[], info[], button1[], button2[]) {
		new _func_name[36] = "dia_";
		strcat(_func_name, dialog);
		dialog_id[playerid] = funcidx(_func_name)+1;
		if(!dialog_id[playerid] || !strcmp(dialog, "0")) return ShowInfoDialog(playerid, caption, info);

		strcat(dialog_array[playerid], _func_name);
		return ShowPlayerDialog(playerid, dialog_id[playerid], style, caption, info, button1, button2);
}


#if defined _ALS_ShowPlayerDialog
    #undef ShowPlayerDialog
#else
    #define _ALS_ShowPlayerDialog
#endif

#define ShowPlayerDialog(%0,%1,%2) \ 
		eDialog_ShowPlayerDialog(%0,#%1,%2)




		
public OnDialogResponseError(playerid, dialogid, response, listitem, inputtext[])
{
		printf("[ERROR] eDialog: dialogid's mismatch (playerid = %i, dialogid = %i, dialog = %s, dialog_id[%i] = %i, response = %i, listitem = %i, inputtext = %s)", 
			playerid, dialogid, dialog_array[playerid], playerid, dialog_id[playerid], response, listitem, inputtext);
		return 1;
}
